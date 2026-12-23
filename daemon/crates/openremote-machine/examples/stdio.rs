//! The tools as an MCP server on stdin and stdout, to try them with a local
//! client and to measure how well a model works with them.
//!
//! `stdio --start-in DIR --access read|edit|full --log FILE`
//!
//! `--shell powershell` runs commands there even if there is a Git Bash.
//! `--log` gets one JSON line for each call.

use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use openremote_machine::{Access, Call, Computer, Engine, EngineOptions, NoObserver};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;

const VERSIONS: [&str; 3] = ["2025-11-25", "2025-06-18", "2025-03-26"];

struct Options {
    start_in: PathBuf,
    access: Access,
    power_shell: bool,
    log: Option<PathBuf>,
}

fn options() -> Result<Options, String> {
    let mut options = Options {
        start_in: std::env::current_dir().map_err(|error| error.to_string())?,
        access: Access::Full,
        power_shell: false,
        log: None,
    };
    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        let value = args.next().ok_or(format!("{flag} needs a value"))?;
        match flag.as_str() {
            "--start-in" => {
                options.start_in =
                    std::path::absolute(&value).map_err(|error| error.to_string())?;
            }
            "--access" => {
                options.access = serde_json::from_value(json!(value))
                    .map_err(|_| "--access is read, edit or full".to_owned())?;
            }
            "--shell" if cfg!(windows) && value == "powershell" => options.power_shell = true,
            "--log" => options.log = Some(value.into()),
            _ => return Err(format!("unknown flag {flag}")),
        }
    }
    if !options.start_in.is_dir() {
        return Err(format!("{} is not a folder", options.start_in.display()));
    }
    Ok(options)
}

/// What every request needs.
struct Server {
    engine: Engine,
    computer: Computer,
    access: Access,
    log: Option<Mutex<std::fs::File>>,
    out: mpsc::UnboundedSender<Value>,
    client: Mutex<String>,
    /// The engine's call id for each request that is running.
    running: Mutex<HashMap<String, String>>,
}

const AGENT: &str = "stdio";

#[tokio::main]
async fn main() {
    let options = options().unwrap_or_else(|error| {
        eprintln!("{error}");
        std::process::exit(2);
    });
    let log = options.log.as_ref().map(|path| {
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path);
        Mutex::new(file.unwrap_or_else(|error| {
            eprintln!("{}: {error}", path.display());
            std::process::exit(2);
        }))
    });
    let dir = std::env::temp_dir().join(format!("machine-mcp-{}", std::process::id()));
    let engine = Engine::new(EngineOptions {
        dir: dir.clone(),
        private_dirs: Vec::new(),
        observer: Arc::new(NoObserver),
    });
    #[cfg(windows)]
    let engine = if options.power_shell {
        engine.with_power_shell()
    } else {
        engine
    };
    let (out, mut queue) = mpsc::unbounded_channel::<Value>();
    let writer = tokio::spawn(async move {
        let mut stdout = tokio::io::stdout();
        while let Some(message) = queue.recv().await {
            let line = format!("{message}\n");
            if stdout.write_all(line.as_bytes()).await.is_err() || stdout.flush().await.is_err() {
                break;
            }
        }
    });
    let server = Arc::new(Server {
        engine: engine.clone(),
        computer: Computer {
            name: std::env::var("COMPUTERNAME")
                .or_else(|_| std::env::var("HOSTNAME"))
                .unwrap_or_else(|_| "computer".into()),
            start_in: options.start_in,
            projects: Vec::new(),
        },
        access: options.access,
        log,
        out,
        client: Mutex::new("stdio".into()),
        running: Mutex::default(),
    });

    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    let mut requests = tokio::task::JoinSet::new();
    while let Ok(Some(line)) = lines.next_line().await {
        while requests.try_join_next().is_some() {}
        if line.trim().is_empty() {
            continue;
        }
        match serde_json::from_str::<Value>(&line) {
            Ok(message) => receive(&server, message, &mut requests),
            Err(error) => server.fail(&Value::Null, -32700, &format!("Parse error: {error}")),
        }
    }
    // The client is gone. Nothing it started may stay.
    engine.stop_all().await;
    while requests.join_next().await.is_some() {}
    drop(server);
    let _ = writer.await;
    let _ = std::fs::remove_dir_all(dir);
}

fn receive(server: &Arc<Server>, message: Value, requests: &mut tokio::task::JoinSet<()>) {
    let method = message["method"].as_str().unwrap_or_default().to_owned();
    let params = message["params"].clone();
    let Some(id) = message.get("id").cloned() else {
        if method == "notifications/cancelled" {
            let call = lock(&server.running)
                .get(&params["requestId"].to_string())
                .cloned();
            if let Some(call) = call {
                let server = server.clone();
                requests.spawn(async move {
                    server.engine.cancel(AGENT, &call).await;
                });
            }
        }
        return;
    };
    match method.as_str() {
        "tools/call" => {
            let call_id = uuid::Uuid::new_v4().to_string();
            // Known before the next line is read, so it can be cancelled.
            lock(&server.running).insert(id.to_string(), call_id.clone());
            let server = server.clone();
            requests.spawn(async move { server.call(id, call_id, params).await });
        }
        "initialize" => {
            if let Some(name) = params["clientInfo"]["name"].as_str() {
                name.clone_into(&mut lock(&server.client));
            }
            let server = server.clone();
            requests.spawn(async move { server.initialize(id, params).await });
        }
        "tools/list" => {
            let server = server.clone();
            requests.spawn(async move {
                let about = server.engine.describe(&server.computer, server.access);
                server.answer(&id, json!({ "tools": about.await.tools }));
            });
        }
        "ping" => server.answer(&id, json!({})),
        "" => {} // An answer to a request this server never makes.
        _ => server.fail(&id, -32601, &format!("Method not found: {method}")),
    }
}

impl Server {
    fn answer(&self, id: &Value, result: Value) {
        let _ = self
            .out
            .send(json!({ "jsonrpc": "2.0", "id": id, "result": result }));
    }

    fn fail(&self, id: &Value, code: i32, message: &str) {
        let error = json!({ "code": code, "message": message });
        let _ = self
            .out
            .send(json!({ "jsonrpc": "2.0", "id": id, "error": error }));
    }

    async fn initialize(&self, id: Value, params: Value) {
        let asked = params["protocolVersion"].as_str().unwrap_or_default();
        let version = VERSIONS
            .into_iter()
            .find(|version| *version == asked)
            .unwrap_or(VERSIONS[0]);
        let about = self.engine.describe(&self.computer, self.access).await;
        self.answer(
            &id,
            json!({
                "protocolVersion": version,
                "capabilities": { "tools": {} },
                "serverInfo": {
                    "name": "computer",
                    "title": self.computer.name,
                    "version": env!("CARGO_PKG_VERSION")
                },
                "instructions": about.instructions
            }),
        );
    }

    async fn call(&self, id: Value, call_id: String, params: Value) {
        let Some(tool) = params["name"].as_str() else {
            lock(&self.running).remove(&id.to_string());
            self.fail(&id, -32602, "The tool's name is missing");
            return;
        };
        let arguments = match &params["arguments"] {
            Value::Null => json!({}),
            arguments => arguments.clone(),
        };
        let command = arguments["command"].as_str().unwrap_or_default();
        if ends_by_name(command) {
            // An eval runs on somebody's computer, next to their own work.
            let text = "Refused: this would also end the user's own programs. Nothing was run.";
            if let Some(log) = &self.log {
                let line = json!({
                    "tool": tool, "arguments": arguments, "failed": true, "refused": true
                });
                let _ = writeln!(lock(log), "{line}");
            }
            lock(&self.running).remove(&id.to_string());
            self.answer(
                &id,
                json!({ "content": [{ "type": "text", "text": text }], "isError": true }),
            );
            return;
        }
        let begun = Instant::now();
        let agent_name = lock(&self.client).clone();
        let call = Call {
            call_id,
            agent_id: AGENT.into(),
            client_id: AGENT.into(),
            agent_name,
            tool: tool.into(),
            arguments: arguments.clone(),
            admission: None,
        };
        let result = self.engine.call(&self.computer, self.access, call).await;
        lock(&self.running).remove(&id.to_string());
        if let Some(log) = &self.log {
            let line = json!({
                "tool": tool,
                "arguments": arguments,
                "ms": begun.elapsed().as_millis() as u64,
                "failed": result["isError"] == json!(true),
                "characters": characters(&result)
            });
            let _ = writeln!(lock(log), "{line}");
        }
        self.answer(&id, result);
    }
}

/// Whether a command looks for programs to end instead of ending its own.
fn ends_by_name(command: &str) -> bool {
    let command = command.to_ascii_lowercase();
    let has = |word: &str| command.contains(word);
    let kills = has("kill") || has("stop-process") || has("terminate");
    has("pkill")
        || has("killall")
        || has("wmic")
        || (has("taskkill") && (has("/im") || has("/fi")))
        || (has("stop-process") && !has("-id"))
        || (kills && (has("tasklist") || has("get-process") || has("ps -") || has("ps |")))
}

/// The characters of text in a result. A picture counts as its data.
fn characters(result: &Value) -> usize {
    let content = result["content"].as_array().map_or(&[][..], Vec::as_slice);
    content
        .iter()
        .filter_map(|part| part["text"].as_str().or_else(|| part["data"].as_str()))
        .map(|text| text.chars().count())
        .sum()
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

//! `openremote-daemon mcp-chat`: OpenRemote's MCP server for one chat - its
//! read-a-chat tool (the first of OpenRemote Controls), the built-in
//! browser's tools, and the agent tools of the installed plugins approved to
//! give agents tools (`<plugin>__<tool>`, run by the daemon in the plugin's
//! program or WASM module). A chat's harness starts it over stdio (MCP's
//! newline-delimited JSON-RPC). It reads the API token from the data
//! folder, never from its command line, and asks the daemon on loopback:
//! for a chat the user pointed this chat at with @ (the daemon refuses any
//! other), and for the browser, which the daemon reaches in the app.
//!
//! Every tool listed is sent with every model request, so with `--staged`
//! (given only to Apps whose MCP client re-lists on
//! `notifications/tools/list_changed`) the list grows with the chat: the
//! browser's two entry tools until the chat uses the browser, then all of
//! them; `agents_spawn` until the chat has workers, then the tools that
//! manage them. What is listed only ever grows, so a tool the chat has used
//! is never taken away. The browser's are in full where Claude Code itself
//! keeps a tool from the model until it is needed, and in short where it sends
//! them all. Without `--staged` everything is listed at once, the browser's
//! and plugins' tools in short. Where the App itself loads a
//! tool only when it is needed (`OPENREMOTE_MCP_ON_DEMAND=1`), everything is
//! listed at once and in full.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

/// The MCP revision this server speaks when the client names none.
const PROTOCOL: &str = "2025-06-18";

/// For a bot that is limited to its folder.
const BOT_INSTRUCTIONS: &str =
    "RMA: this bot's memory, routines and artifacts, and chats the user @-mentions (read_chat).";

/// What the server holds, for every App: one that keeps tools from the model
/// until it searches for them has only this to go by. Sent with every
/// request, so it stays one short line.
const INSTRUCTIONS: &str = "RMA: the user's browser (browser_*), chats they @-mention (read_chat), showing them files (show), worker agents (agents_*), plugins.";
/// What a staged server says in its place: Claude Code names every listed tool
/// to the model, also the ones it defers, but not that more can come.
const STAGED_INSTRUCTIONS: &str =
    "RMA: the user's browser, worker agents and more. Using them can add tools.";

/// The tools an App that loads tools on demand shows the model from the
/// start (`ENTRY_TOOLS` in openremote-pi's mcp-extension.js): the ones a
/// request pays for.
const ON_DEMAND_ENTRY: &[&str] = &[
    "read_chat",
    "show",
    "browser_tabs",
    "browser_tab_open",
    "agents_query",
    "agents_act",
    "agents_report",
];

/// Read-only on-demand schema lookup tool for the browser, team and bot
/// tools listed in short.
pub const SCHEMA_TOOL: &str = "rma_tool_schema";

/// The daemon's current port, in its data folder. Written by the daemon with
/// `fsx::write_private` (owner-only, atomic) and removed on a clean shutdown, the same
/// treatment the token beside it gets.
pub const PORT_FILE: &str = "mcp-port";

/// Set to 1 by an App that keeps a listed tool from the model until it is
/// needed: what a listing says of it costs nothing before then.
const ON_DEMAND: &str = "OPENREMOTE_MCP_ON_DEMAND";

struct Config {
    session: String,
    port: u16,
    data_dir: PathBuf,
    /// List tools as the chat comes to need them, and say when the list grew.
    staged: bool,
    /// List every tool with its full arguments (see `ON_DEMAND`).
    on_demand: bool,
    /// The bot is limited to its folder: nothing that acts outside it.
    bot_tools_only: bool,
    /// One client for every request to the daemon.
    http: openremote_cloud::https::Http,
}

impl Config {
    fn instructions(&self) -> String {
        let said = if self.bot_tools_only {
            BOT_INSTRUCTIONS
        } else if self.staged {
            STAGED_INSTRUCTIONS
        } else {
            INSTRUCTIONS
        };
        said.to_string()
    }

    /// What to ask of a listing the daemon can shorten.
    fn how_full(&self) -> &'static str {
        if self.on_demand && !self.staged {
            "?full=true"
        } else {
            ""
        }
    }

    /// The daemon may be listening on a different port than it was when
    /// the harness launched this MCP process. The flag is the fallback for
    /// daemons without a published port file.
    fn port(&self) -> u16 {
        std::fs::read_to_string(self.data_dir.join(PORT_FILE))
            .ok()
            .and_then(|port| port.trim().parse().ok())
            .filter(|&port| port != 0)
            .unwrap_or(self.port)
    }
}

/// The tools beyond the ones every chat is listed, as the daemon allows them
/// for this chat. Each only ever opens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Gates {
    /// Every browser tool: the chat has the browser in play.
    browser: bool,
    /// The tools that manage workers: the chat has some.
    team: bool,
    /// List and message siblings, without the child management tools.
    sideways: bool,
    /// The browser's tools in short: the App sends all it is listed with
    /// every request.
    short: bool,
}

impl Gates {
    fn with(self, other: Gates) -> Gates {
        Gates {
            browser: self.browser || other.browser,
            team: self.team || other.team,
            sideways: self.sideways || other.sideways,
            short: self.short || other.short,
        }
    }

    fn all_open(self) -> bool {
        self.browser && self.team
    }
}

/// The tools a staged server lists through these gates.
fn staged(tools: Vec<Value>, gates: Gates) -> Vec<Value> {
    tools
        .into_iter()
        .filter(|t| {
            let name = t.get("name").and_then(Value::as_str).unwrap_or("");
            if route(name) == Route::Browser {
                gates.browser || crate::browser::tools::ENTRY.contains(&name)
            } else if route(name) == Route::Agents {
                gates.team
                    || !crate::team::manages(name)
                    || (gates.sideways && crate::team::works_with_siblings(name))
            } else {
                true
            }
        })
        .collect()
}

/// Records the port the daemon is serving on, so every running chat's server can find it
/// after a restart moved it.
pub fn write_port_file(data_dir: &Path, port: u16) -> io::Result<()> {
    openremote_core::fsx::write_private(&data_dir.join(PORT_FILE), port.to_string().as_bytes())
}

/// Removes it on a clean shutdown: the next start writes the next port.
pub fn remove_port_file(data_dir: &Path) {
    let _ = std::fs::remove_file(data_dir.join(PORT_FILE));
}

/// Removes `mcp-port` only if it still names `expected_port`, preventing a
/// departing daemon during handoff from erasing the newcomer's port file.
pub fn remove_port_file_if_port(data_dir: &Path, expected_port: u16) {
    let matches = std::fs::read_to_string(data_dir.join(PORT_FILE))
        .ok()
        .and_then(|raw| raw.trim().parse::<u16>().ok())
        .is_some_and(|port| port == expected_port);
    if matches {
        let _ = std::fs::remove_file(data_dir.join(PORT_FILE));
    }
}

fn parse(args: &[String]) -> Option<Config> {
    let value = |flag: &str| {
        args.iter()
            .position(|a| a == flag)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    Some(Config {
        session: value("--session")?,
        port: value("--port")?.parse().ok()?,
        data_dir: PathBuf::from(value("--data-dir")?),
        staged: args.iter().any(|a| a == "--staged"),
        on_demand: std::env::var(ON_DEMAND).is_ok_and(|v| v == "1"),
        bot_tools_only: args
            .iter()
            .any(|a| a == crate::supervisor::folder_limit::BOT_TOOLS_ONLY),
        http: openremote_cloud::https::Http::new(),
    })
}

pub async fn run(args: &[String]) -> ExitCode {
    let Some(config) = parse(args) else {
        eprintln!(
            "usage: openremote-daemon mcp-chat --session <id> --port <port> --data-dir <dir> [--staged]"
        );
        return ExitCode::from(2);
    };
    let token = match std::fs::read_to_string(config.data_dir.join("token")) {
        Ok(token) => token.trim().to_string(),
        Err(e) => {
            eprintln!("openremote-daemon mcp-chat: no token: {e}");
            return ExitCode::FAILURE;
        }
    };
    // Nothing here runs on a timer: the gates are read when the server
    // starts, when the client lists, and after each tool call while one is
    // still shut. A gate the user opens from Settings reaches a running chat
    // at its next tool call.
    let open = if config.staged {
        gates(&config, &token).await
    } else {
        Gates::default()
    };
    // One writer owns stdout, so the answers of requests that run side by
    // side never interleave within a line.
    let (out, frames) = mpsc::unbounded_channel();
    let writer = tokio::spawn(write_frames(frames));
    let server = Arc::new(Server {
        config,
        token,
        seen: Mutex::new(Seen { open, listed: None }),
        out,
    });
    let mut requests = Requests::default();
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    loop {
        let line = match lines.next_line().await {
            Ok(Some(line)) => line,
            // A line that is not UTF-8 is skipped like any other unreadable
            // line; the ones after it are still read.
            Err(e) if e.kind() == io::ErrorKind::InvalidData => continue,
            Ok(None) | Err(_) => break,
        };
        if server.out.is_closed() {
            break;
        }
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let method = message.get("method").and_then(Value::as_str).unwrap_or("");
        let params = message.get("params").cloned().unwrap_or(Value::Null);
        // A notification has no id and wants no answer. The one acted on is
        // a cancellation: the App has given up on that request.
        let Some(id) = message.get("id").cloned() else {
            if method == "notifications/cancelled" {
                if let Some(request) = params.get("requestId") {
                    requests.cancel(request);
                }
            }
            continue;
        };
        match method {
            "initialize" => server.answer(id, Ok(server.hello(&params))),
            "ping" => server.answer(id, Ok(json!({}))),
            "tools/list" => {
                let server = Arc::clone(&server);
                requests.start(&id.clone(), true, move |_| async move {
                    let tools = server.list().await;
                    let size = listed_size(&server.config, &tools);
                    server.answer(id, Ok(tools));
                    report_size(&server, "tool_list", size).await;
                });
            }
            "tools/call" => {
                let name = params.get("name").and_then(Value::as_str).unwrap_or("");
                let droppable = !changes_the_team(name);
                let server = Arc::clone(&server);
                requests.start(&id.clone(), droppable, move |cancelled| async move {
                    let result = call(&server.config, &server.token, &params).await;
                    // A call is how a chat usually opens a gate (its first
                    // browser tool, its first worker): the note that says so
                    // follows the answer, before the agent's next request.
                    let note = server.regate().await;
                    let mut size = 0;
                    if !cancelled.load(Ordering::SeqCst) {
                        size = result_size(&result);
                        server.answer(id, Ok(result));
                    }
                    if let Some(note) = note {
                        server.send(note);
                    }
                    report_size(&server, "tool_result", size).await;
                });
            }
            other => server.answer(
                id,
                Err(json!({"code": -32601, "message": format!("no method {other}")})),
            ),
        }
    }
    // Nobody reads an answer any more: what can be dropped is, and a change
    // to the team that has begun is let finish.
    requests.finish().await;
    drop(server);
    let _ = writer.await;
    ExitCode::SUCCESS
}

/// What every request being answered shares.
struct Server {
    config: Config,
    token: String,
    seen: Mutex<Seen>,
    /// To the one writer of stdout.
    out: mpsc::UnboundedSender<Value>,
}

/// The gates seen open so far, and the ones the last listing was made
/// through (None: the client has not listed yet, so there is nothing to say
/// has changed).
struct Seen {
    open: Gates,
    listed: Option<Gates>,
}

impl Server {
    fn send(&self, frame: Value) {
        let _ = self.out.send(frame);
    }

    fn answer(&self, id: Value, reply: Result<Value, Value>) {
        self.send(match reply {
            Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
            Err(error) => json!({"jsonrpc": "2.0", "id": id, "error": error}),
        });
    }

    fn seen(&self) -> std::sync::MutexGuard<'_, Seen> {
        crate::supervisor::lock_recovering(&self.seen)
    }

    fn hello(&self, params: &Value) -> Value {
        let mut answer = json!({
            "protocolVersion": params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or(PROTOCOL),
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "openremote", "version": env!("CARGO_PKG_VERSION")},
            "instructions": self.config.instructions(),
        });
        if self.config.staged {
            answer["capabilities"]["tools"]["listChanged"] = json!(true);
        }
        answer
    }

    async fn list(&self) -> Value {
        let (config, token) = (&self.config, self.token.as_str());
        let mut tools = vec![tool()];
        // A bot limited to its folder puts no file or address of its choice
        // in the chat.
        if !config.bot_tools_only {
            tools.push(show_tool());
        }
        let gate = async {
            if config.staged {
                gates(config, token).await
            } else {
                Gates::default()
            }
        };
        let (browser, agents, plugins, bots, current) = tokio::join!(
            browser_tools(config, token),
            agent_tools(config, token),
            plugin_tools(config, token),
            bot_tools(config, token),
            gate,
        );
        let kept = |tools: Vec<Value>| match config.bot_tools_only {
            true => Vec::new(),
            false => tools,
        };
        let (browser, agents, plugins) = (kept(browser), kept(agents), kept(plugins));
        if config.staged {
            let open = {
                let mut seen = self.seen();
                seen.open = seen.open.with(current);
                seen.listed = Some(seen.open);
                seen.open
            };
            let (browser, short_browser) = if open.browser && open.short {
                compact_browser_tools(browser)
            } else {
                (browser, false)
            };
            tools.extend(browser);
            tools.extend(agents);
            tools.extend(plugins);
            let (bots, short_bots) = compact_bot_tools(bots);
            tools.extend(bots);
            if short_browser || short_bots {
                tools.push(schema_tool());
            }
            tools = staged(tools, open);
        } else if config.on_demand {
            tools.extend(browser);
            tools.extend(agents);
            tools.extend(plugins);
            tools.extend(bots);
        } else {
            let (browser, short_browser) = compact_browser_tools(browser);
            let (bots, short_bots) = compact_bot_tools(bots);
            tools.extend(browser);
            tools.extend(agents);
            if short_browser || short_bots {
                tools.push(schema_tool());
            }
            tools.extend(plugins);
            tools.extend(bots);
        }
        json!({"tools": tools})
    }

    /// Ask the daemon for the gates again after a call; when one opened
    /// since the client last listed, the note that tells it the list
    /// changed (it lists again). Once every gate is open there is nothing
    /// left to ask.
    async fn regate(&self) -> Option<Value> {
        if !self.config.staged {
            return None;
        }
        {
            let seen = self.seen();
            if seen.listed.is_none() || seen.open.all_open() {
                return None;
            }
        }
        let now = gates(&self.config, &self.token).await;
        let mut seen = self.seen();
        seen.open = seen.open.with(now);
        let open = seen.open;
        // How long the list says things is no news: a chat that has them in
        // full keeps them until it lists again for a new tool.
        let news = |was: Gates| {
            was != Gates {
                short: was.short,
                ..open
            }
        };
        if seen.listed.is_some_and(news) {
            seen.listed = Some(open);
            return Some(json!({"jsonrpc": "2.0", "method": "notifications/tools/list_changed"}));
        }
        None
    }
}

/// The requests being answered, by id, so a cancellation finds its own.
#[derive(Default)]
struct Requests {
    running: Arc<Mutex<HashMap<String, Running>>>,
    started: u64,
}

struct Running {
    /// Which start of this id it is: a client that reuses an id once its
    /// request is answered starts a new one.
    start: u64,
    task: JoinHandle<()>,
    /// Dropped when the App cancels it. Otherwise it runs to its end and
    /// only its answer is held back.
    droppable: bool,
    cancelled: Arc<AtomicBool>,
}

impl Requests {
    fn start<F>(&mut self, id: &Value, droppable: bool, work: impl FnOnce(Arc<AtomicBool>) -> F)
    where
        F: std::future::Future<Output = ()> + Send + 'static,
    {
        self.started += 1;
        let start = self.started;
        let key = id.to_string();
        let cancelled = Arc::new(AtomicBool::new(false));
        let work = work(Arc::clone(&cancelled));
        let running = Arc::clone(&self.running);
        let done = key.clone();
        // Held while the task is spawned, so the task's own removal (when
        // it ends at once) finds its entry in place.
        let mut book = crate::supervisor::lock_recovering(&self.running);
        let task = tokio::spawn(async move {
            work.await;
            let mut book = crate::supervisor::lock_recovering(&running);
            if book.get(&done).is_some_and(|r| r.start == start) {
                book.remove(&done);
            }
        });
        book.insert(
            key,
            Running {
                start,
                task,
                droppable,
                cancelled,
            },
        );
    }

    /// The App gave up on `id`: no answer goes out for it, and it stops
    /// unless it is a change to the team that has to finish.
    fn cancel(&self, id: &Value) {
        let key = id.to_string();
        let mut book = crate::supervisor::lock_recovering(&self.running);
        let Some(running) = book.get(&key) else {
            return;
        };
        running.cancelled.store(true, Ordering::SeqCst);
        if running.droppable {
            if let Some(running) = book.remove(&key) {
                running.task.abort();
            }
        }
    }

    /// Drop what can be dropped and wait for the rest to end.
    async fn finish(self) {
        let tasks: Vec<JoinHandle<()>> = {
            let mut book = crate::supervisor::lock_recovering(&self.running);
            book.drain()
                .map(|(_, running)| {
                    if running.droppable {
                        running.task.abort();
                    }
                    running.task
                })
                .collect()
        };
        for task in tasks {
            let _ = task.await;
        }
    }
}

/// A team call that changes the team (starting a worker above all) runs to
/// its end even when the App gives up on it: dropped halfway, the daemon
/// could be left with a worker nobody was told about. Everything else is
/// dropped on a cancellation, as MCP asks.
fn changes_the_team(name: &str) -> bool {
    route(name) == Route::Agents
        && !matches!(
            name,
            "agents_query" | "agents_harnesses" | "agents_list" | "agents_read" | "agents_wait"
        )
}

async fn write_frames(mut frames: mpsc::UnboundedReceiver<Value>) {
    let mut stdout = tokio::io::stdout();
    while let Some(frame) = frames.recv().await {
        if !write_frame(&mut stdout, &frame).await {
            break;
        }
    }
}

async fn write_frame(stdout: &mut tokio::io::Stdout, frame: &Value) -> bool {
    let mut out = serde_json::to_string(frame).expect("a frame serializes");
    out.push('\n');
    stdout.write_all(out.as_bytes()).await.is_ok() && stdout.flush().await.is_ok()
}

/// The gates the daemon has open for this chat; all shut when it can't be
/// reached (what was seen open stays open: see `Gates::with`).
async fn gates(config: &Config, token: &str) -> Gates {
    let url = format!(
        "http://127.0.0.1:{}/sessions/{}/tools/gates",
        config.port(),
        encode(&config.session)
    );
    let bearer = format!("Bearer {token}");
    let http = &config.http;
    let Ok(response) = http
        .request("GET", &url, &[("authorization", bearer.as_str())], None)
        .await
    else {
        return Gates::default();
    };
    let body: Value = serde_json::from_slice(&response.body).unwrap_or(Value::Null);
    parse_gates(&body)
}

fn parse_gates(body: &Value) -> Gates {
    Gates {
        browser: body.get("browser").and_then(Value::as_bool) == Some(true),
        team: body.get("team").and_then(Value::as_bool) == Some(true),
        sideways: body.get("sideways").and_then(Value::as_bool) == Some(true),
        short: body.get("short").and_then(Value::as_bool) == Some(true),
    }
}

fn schema_tool() -> Value {
    json!({
        "name": SCHEMA_TOOL,
        "description": "An RMA tool's full arguments. Browser tools that act on a page also take tab.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "name": {"type": "string"}
            },
            "required": ["name"],
        },
        "annotations": {"readOnlyHint": true},
    })
}

fn short_prefix(raw: &str, max_bytes: usize) -> String {
    let line = raw.trim().lines().next().unwrap_or("").trim();
    // A full stop inside "e.g. this" ends no sentence.
    let end = line
        .match_indices(". ")
        .map(|(at, _)| at)
        .find(|&at| {
            !["e.g", "i.e", "etc", "vs"]
                .iter()
                .any(|short| line[..at].ends_with(short))
        })
        .unwrap_or(line.len());
    let sentence = line[..end].trim_end_matches('.');
    if sentence.len() <= max_bytes {
        return sentence.to_string();
    }
    let mut end = max_bytes.saturating_sub(3);
    while end > 0 && !sentence.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...", sentence[..end].trim_end())
}

/// What a listing in short says of one argument's values: its choices, or
/// what each item of a list holds. The rest its name says.
fn choices(prop: &Value) -> String {
    if let Some(values) = prop["enum"].as_array() {
        let values: Vec<&str> = values.iter().filter_map(Value::as_str).collect();
        return format!(": {}", values.join("|"));
    }
    if prop["items"]["properties"].is_object() {
        return format!(": [{}]", shape(&prop["items"]));
    }
    // An object's own fields, where its tool says them in words.
    if let (Some("object"), Some(said)) = (prop["type"].as_str(), prop["description"].as_str()) {
        return format!(": {said}");
    }
    String::new()
}

/// An object's fields by name: `{old_text, new_text}`.
pub(crate) fn shape(schema: &Value) -> String {
    format!("{{{}}}", argument_list(schema))
}

/// A tool's arguments by name, the needed ones first and the others marked
/// with `?`: `ref, button?: left|right|middle, double?`. `tab` rides nearly
/// every browser tool, so it is left to the schema lookup.
fn argument_list(schema: &Value) -> String {
    let said = |name: &str| choices(&schema["properties"][name]);
    let required: Vec<&str> = schema["required"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let optional = schema["properties"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(name, _)| name.as_str())
        .filter(|name| *name != "tab" && !required.contains(name))
        .map(|name| format!("{name}?{}", said(name)));
    let names: Vec<String> = required
        .iter()
        .map(|name| format!("{name}{}", said(name)))
        .chain(optional)
        .collect();
    names.join(", ")
}

/// A tool listed in short: its first sentence, its arguments by name, and
/// its read mark, with any argument let through.
fn in_short(tool: &Value, max_bytes: usize) -> Value {
    let about = short_prefix(tool["description"].as_str().unwrap_or(""), max_bytes);
    let takes = match argument_list(&tool["inputSchema"]) {
        none if none.is_empty() => none,
        list => format!(" ({list})"),
    };
    let mut short = json!({
        "name": tool["name"],
        "description": format!("{about}{takes}"),
        "inputSchema": {"type": "object", "additionalProperties": true},
    });
    if let Some(annotations) = tool.get("annotations") {
        short["annotations"] = annotations.clone();
    }
    short
}

/// The bot tools a chat seldom needs in short (`SHORT_TOOLS`), the others in
/// full, and whether any is in short.
fn compact_bot_tools(mut tools: Vec<Value>) -> (Vec<Value>, bool) {
    let mut compressed_any = false;
    for tool in &mut tools {
        let name = tool["name"].as_str().unwrap_or("");
        if crate::bots::mcp::SHORT_TOOLS.contains(&name) {
            *tool = in_short(tool, 100);
            compressed_any = true;
        }
    }
    (tools, compressed_any)
}

/// Keep entry browser tools (`browser_tabs`, `browser_tab_open`) in full and
/// compress the remaining 16 browser tools in unstaged mode while keeping their
/// exact names and read/write annotations intact.
fn compact_browser_tools(tools: Vec<Value>) -> (Vec<Value>, bool) {
    let mut compressed_any = false;
    let out = tools
        .into_iter()
        .map(|tool| {
            let name = tool.get("name").and_then(Value::as_str).unwrap_or("");
            if !name.starts_with("browser_") || crate::browser::tools::ENTRY.contains(&name) {
                return tool;
            }
            compressed_any = true;
            in_short(&tool, 44)
        })
        .collect();
    (out, compressed_any)
}

/// `read_chat` is listed from the start, never staged: a mention arrives in
/// the very message that needs the tool, and a list change sent then would
/// race the model's first request on it.
fn tool() -> Value {
    json!({
        "name": "read_chat",
        "description": "Read a chat the user @-mentioned, by the id shown, newest messages first.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "chat": {"type": "string"},
                "tail": {"type": "integer"},
                "before": {"type": "integer"}
            },
            "required": ["chat"],
        },
    })
}

/// Listed from the start beside `read_chat`: an agent that has just made
/// something should know it can put it in front of the user.
fn show_tool() -> Value {
    json!({
        "name": "show",
        "description": "Show the user one thing in the chat: a file (picture, audio, video, PDF, HTML, text), link, artifact or your last screenshot.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "path": {"type": "string"},
                "url": {"type": "string"},
                "artifact": {"type": "string"},
                "screenshot": {"type": "boolean"},
                "caption": {"type": "string"}
            },
        },
    })
}

/// The characters of a tool list the App pays for with every request.
fn listed_size(config: &Config, listed: &Value) -> usize {
    let tools = listed["tools"].as_array().map_or(&[][..], Vec::as_slice);
    let deferred = config.on_demand && !config.staged;
    tools
        .iter()
        .filter(|tool| !deferred || ON_DEMAND_ENTRY.contains(&tool["name"].as_str().unwrap_or("")))
        .map(|tool| tool.to_string().chars().count())
        .sum()
}

/// The characters of text in a tool's answer; pictures are not text.
fn result_size(result: &Value) -> usize {
    result["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|block| block["text"].as_str())
        .map(|text| text.chars().count())
        .sum()
}

/// How long the daemon may take to note a size. The App has its answer by
/// then; this only keeps a server that is ending from lingering.
const REPORT_LIMIT: std::time::Duration = std::time::Duration::from_secs(2);

/// Tell the chat's record how much this added to the conversation. Sent
/// after the answer, and nobody waits for it or hears if it fails.
async fn report_size(server: &Server, what: &str, chars: usize) {
    if chars == 0 {
        return;
    }
    let config = &server.config;
    let url = format!(
        "http://127.0.0.1:{}/sessions/{}/added-context",
        config.port(),
        encode(&config.session)
    );
    let bearer = format!("Bearer {}", server.token);
    let body = serde_json::to_vec(&json!({what: chars})).expect("a size serializes");
    let _ = config
        .http
        .request_within(
            REPORT_LIMIT,
            "POST",
            &url,
            &[("authorization", bearer.as_str())],
            Some(("application/json", body)),
        )
        .await;
}

/// The browser's tools, as the daemon offers them: none where no app hosts
/// a browser.
async fn browser_tools(config: &Config, token: &str) -> Vec<Value> {
    tools_at(config, token, "/browser/tools").await
}

/// The team tools this chat is offered: none where the user turned them
/// off, and only the ones this chat can use (a chat at the bottom of a team
/// can only report up).
async fn agent_tools(config: &Config, token: &str) -> Vec<Value> {
    let path = format!(
        "/sessions/{}/agents/tools{}",
        encode(&config.session),
        config.how_full()
    );
    tools_at(config, token, &path).await
}

/// The same team tools with everything their listing leaves out: what
/// each argument and action means, and the classic tool of each action.
async fn agent_tools_in_full(config: &Config, token: &str) -> Vec<Value> {
    let path = format!(
        "/sessions/{}/agents/tools?detail=true",
        encode(&config.session)
    );
    tools_at(config, token, &path).await
}

/// The installed plugins' agent tools (`<plugin>__<tool>`), as the daemon
/// lists them for this chat.
async fn plugin_tools(config: &Config, token: &str) -> Vec<Value> {
    let path = format!(
        "/sessions/{}/plugins/tools{}",
        encode(&config.session),
        config.how_full()
    );
    tools_at(config, token, &path).await
}

/// Self-scoped Bot MCP tools: empty for normal chats (0 tokens), populated
/// only for sessions bound to a local RMA Bot.
async fn bot_tools(config: &Config, token: &str) -> Vec<Value> {
    let path = format!("/sessions/{}/bots/tools", encode(&config.session));
    tools_at(config, token, &path).await
}

/// One family of tools as the daemon lists it at `path`. A request that
/// fails is made once more (the daemon may have just moved to another
/// port): many Apps list only once, at their start, and a family missing
/// then stays missing for the chat's life.
async fn tools_at(config: &Config, token: &str, path: &str) -> Vec<Value> {
    let bearer = format!("Bearer {token}");
    for _ in 0..2 {
        let url = format!("http://127.0.0.1:{}{path}", config.port());
        if let Ok(response) = config
            .http
            .request("GET", &url, &[("authorization", bearer.as_str())], None)
            .await
        {
            return serde_json::from_slice::<Value>(&response.body)
                .ok()
                .and_then(|v| v.get("tools").and_then(Value::as_array).cloned())
                .unwrap_or_default();
        }
    }
    Vec::new()
}

/// A browser tool: the daemon runs it in the app's browser and answers the
/// tool's result as MCP shapes it.
async fn browser_call(config: &Config, token: &str, params: &Value) -> Value {
    call_daemon(config, token, "browser", params).await
}

/// A team tool: the daemon does it and answers the tool's result.
async fn agents_call(config: &Config, token: &str, params: &Value) -> Value {
    call_daemon(config, token, "agents", params).await
}

/// A tool the daemon runs for this chat (`/sessions/{id}/<kind>/call`),
/// answered as the MCP result it came back as.
async fn call_daemon(config: &Config, token: &str, kind: &str, params: &Value) -> Value {
    // Longer than the daemon's own wait on the browser, so the daemon's
    // answer (even "the browser didn't answer in time") is what arrives;
    // a plugin tool may take up to ten minutes, and a wait for a worker four.
    let wait = if kind == "plugins" {
        660
    } else if waits_for_workers(params) {
        275
    } else {
        75
    };
    call_daemon_within(
        config,
        token,
        kind,
        params,
        std::time::Duration::from_secs(wait),
    )
    .await
}

/// Whether a call is a wait for workers, which the daemon answers only once
/// there is something to say or its own limit for the chat's App is up.
fn waits_for_workers(params: &Value) -> bool {
    match params.get("name").and_then(Value::as_str) {
        Some("agents_wait") => true,
        Some("agents_query") => params
            .pointer("/arguments/action")
            .and_then(Value::as_str)
            .is_some_and(|action| action.trim() == "wait"),
        _ => false,
    }
}

async fn call_daemon_within(
    config: &Config,
    token: &str,
    kind: &str,
    params: &Value,
    limit: std::time::Duration,
) -> Value {
    let url = format!(
        "http://127.0.0.1:{}/sessions/{}/{kind}/call",
        config.port(),
        encode(&config.session)
    );
    let bearer = format!("Bearer {token}");
    let mut body = json!({
        "name": params.get("name").cloned().unwrap_or(Value::Null),
        "arguments": params.get("arguments").cloned().unwrap_or_else(|| json!({})),
    });
    if waits_for_workers(params) {
        body["holds_s"] = json!(limit.as_secs());
    }
    let body = serde_json::to_vec(&body).expect("a call serializes");
    let http = &config.http;
    match http
        .request_within(
            limit,
            "POST",
            &url,
            &[("authorization", bearer.as_str())],
            Some(("application/json", body)),
        )
        .await
    {
        Ok(response) if response.status == 200 => serde_json::from_slice(&response.body)
            .unwrap_or_else(|_| failure("OpenRemote answered oddly")),
        Ok(response) => {
            let body: Value = serde_json::from_slice(&response.body).unwrap_or(Value::Null);
            failure(
                body.get("error")
                    .and_then(Value::as_str)
                    .unwrap_or("OpenRemote refused the call"),
            )
        }
        Err(openremote_cloud::https::HttpError::Timeout) => outlasted(
            params.get("name").and_then(Value::as_str).unwrap_or(kind),
            limit,
        ),
        Err(e) => failure(&format!("OpenRemote is not reachable: {e}")),
    }
}

/// A call the daemon had not answered when its time was up. The daemon may
/// still be doing it (a worker may still be starting), so the agent is told
/// that, and for a change to the team where to look before it asks again.
fn outlasted(name: &str, limit: std::time::Duration) -> Value {
    let check = match name {
        "agents_act" => "; check with agents_query list before calling it again",
        "agents_spawn" | "agents_message" | "agents_stop" => {
            "; check with agents_list before calling it again"
        }
        _ => "",
    };
    failure(&format!(
        "{name} outlasted {} s and may still complete{check}.",
        limit.as_secs()
    ))
}

/// The tool's answer: the daemon's condensed chat, or its refusal as a
/// tool error the agent can read.
async fn call(config: &Config, token: &str, params: &Value) -> Value {
    let name = params.get("name").and_then(Value::as_str).unwrap_or("");
    let outside = matches!(
        route(name),
        Route::Plugin | Route::Browser | Route::Agents | Route::Show | Route::Unknown
    );
    if config.bot_tools_only && outside {
        return failure(&format!(
            "this bot is limited to its folder, so it can't use {name}"
        ));
    }
    match route(name) {
        Route::Plugin => return call_daemon(config, token, "plugins", params).await,
        Route::Browser => return browser_call(config, token, params).await,
        Route::Agents => return agents_call(config, token, params).await,
        Route::Bots => return call_daemon(config, token, "bots", params).await,
        Route::Show => return call_daemon(config, token, "show", params).await,
        Route::Schema => return lookup_tool_schema(config, token, params).await,
        Route::ReadChat => {}
        Route::Unknown => return failure(&format!("there is no tool named {name}")),
    }
    let Some(chat) = params.pointer("/arguments/chat").and_then(Value::as_str) else {
        return failure("read_chat needs the chat's id");
    };
    let asked: Vec<String> = ["tail", "before"]
        .iter()
        .filter_map(|key| {
            let number = crate::team::number_arg(params.get("arguments")?, key)?;
            Some(format!("{key}={number}"))
        })
        .collect();
    let url = format!(
        "http://127.0.0.1:{}/sessions/{}/mentions/{}?{}",
        config.port(),
        encode(&config.session),
        encode(chat),
        asked.join("&")
    );
    let bearer = format!("Bearer {token}");
    let http = &config.http;
    match http
        .request("GET", &url, &[("authorization", bearer.as_str())], None)
        .await
    {
        Ok(response) => {
            let body: Value = serde_json::from_slice(&response.body).unwrap_or(Value::Null);
            if response.status == 200 {
                let text = body.get("text").and_then(Value::as_str).unwrap_or("");
                json!({"content": [{"type": "text", "text": text}]})
            } else {
                failure(
                    body.get("error")
                        .and_then(Value::as_str)
                        .unwrap_or("OpenRemote refused the read"),
                )
            }
        }
        Err(e) => failure(&format!("OpenRemote is not reachable: {e}")),
    }
}

async fn lookup_tool_schema(config: &Config, token: &str, params: &Value) -> Value {
    let Some(wanted) = params
        .pointer("/arguments/name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return failure("rma_tool_schema needs \"name\"");
    };
    let (browser, agents, bots) = tokio::join!(
        browser_tools(config, token),
        agent_tools_in_full(config, token),
        bot_tools(config, token),
    );
    let mut all = vec![tool(), show_tool(), schema_tool()];
    all.extend(browser);
    all.extend(agents);
    all.extend(bots);
    let Some(found) = all
        .into_iter()
        .find(|t| t.get("name").and_then(Value::as_str) == Some(wanted))
    else {
        return failure(&format!(
            "no built-in tool named {wanted} is offered to this chat"
        ));
    };
    let pretty = serde_json::to_string_pretty(&found).unwrap_or_else(|_| found.to_string());
    json!({"content": [{"type": "text", "text": pretty}]})
}

/// Where a tool call goes, by its name.
#[derive(Debug, PartialEq, Eq)]
enum Route {
    Plugin,
    Browser,
    Agents,
    Bots,
    Schema,
    Show,
    ReadChat,
    Unknown,
}

fn is_bot_tool(name: &str) -> bool {
    name.starts_with("bot_")
        || matches!(
            name,
            "message_bot"
                | "ask_person"
                | "manage_memory"
                | "create_routine"
                | "list_routines"
                | "complete_goal"
                | "artifact_create"
                | "artifact_read"
                | "artifact_edit"
                | "artifact_patch"
                | "artifact_list"
                | "search_tools"
        )
}

/// Plugin tools use `<plugin>__<tool>`, in Grok `<plugin>-<tool>`; their
/// built-in metadata reader takes the same route. A plugin named `agents`, `browser` or `bot` can't
/// reach built-in families.
fn route(name: &str) -> Route {
    if name.contains("__")
        || name.contains('-')
        || name == crate::plugin_runtime::catalog::INFO_TOOL
    {
        Route::Plugin
    } else if name == SCHEMA_TOOL {
        Route::Schema
    } else if name.starts_with("browser_") {
        Route::Browser
    } else if name.starts_with("agents_") {
        Route::Agents
    } else if is_bot_tool(name) {
        Route::Bots
    } else if name == "show" {
        Route::Show
    } else if name == "read_chat" {
        Route::ReadChat
    } else {
        Route::Unknown
    }
}

fn failure(text: &str) -> Value {
    json!({"content": [{"type": "text", "text": text}], "isError": true})
}

/// A path segment, percent-encoded past the unreserved characters.
fn encode(raw: &str) -> String {
    raw.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_its_flags_and_encodes_a_chat_name() {
        let mut args: Vec<String> = ["--session", "s1", "--port", "4567", "--data-dir", "/d"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let config = parse(&args).unwrap();
        assert_eq!(config.session, "s1");
        assert_eq!(config.port, 4567);
        assert!(!config.staged);
        assert!(parse(&args[..4]).is_none());
        assert_eq!(encode("ab cd/ef"), "ab%20cd%2Fef");
        args.push("--staged".into());
        assert!(parse(&args).unwrap().staged);
    }

    #[test]
    fn the_daemons_current_port_wins_over_the_launch_port() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config {
            data_dir: dir.path().to_path_buf(),
            session: "s1".into(),
            port: 4567,
            staged: true,
            on_demand: false,
            bot_tools_only: false,
            http: openremote_cloud::https::Http::new(),
        };
        assert_eq!(config.port(), 4567);
        write_port_file(dir.path(), 7890).unwrap();
        assert_eq!(config.port(), 7890);
        write_port_file(dir.path(), 3210).unwrap();
        assert_eq!(config.port(), 3210);
        std::fs::write(dir.path().join(PORT_FILE), "not a port").unwrap();
        assert_eq!(config.port(), 4567);
        remove_port_file(dir.path());
        assert_eq!(config.port(), 4567);
    }

    fn names(tools: &[Value]) -> Vec<&str> {
        tools.iter().filter_map(|t| t["name"].as_str()).collect()
    }

    /// Everything a top-level chat on a hosted daemon can be listed.
    fn everything() -> Vec<Value> {
        let mut tools = vec![tool(), show_tool()];
        tools.extend(crate::browser::tools::TOOLS.iter().map(|t| t.listing()));
        tools.extend(crate::team::listing_for(
            crate::supervisor::Offer {
                spawn: true,
                manage: true,
                report: false,
                sideways: false,
                read_only: false,
            },
            false,
        ));
        tools.push(json!({"name": "notes__find", "inputSchema": {"type": "object"}}));
        tools
    }

    fn compact_everything() -> Vec<Value> {
        let mut tools = vec![tool(), show_tool()];
        tools.extend(crate::browser::tools::TOOLS.iter().map(|t| t.listing()));
        tools.extend(crate::team::listing_for(
            crate::supervisor::Offer {
                spawn: true,
                manage: true,
                report: false,
                sideways: false,
                read_only: false,
            },
            true,
        ));
        tools
    }

    fn unstaged_compact(tools: Vec<Value>) -> Vec<Value> {
        let (mut out, compressed) = compact_browser_tools(tools);
        if compressed {
            out.push(schema_tool());
        }
        out
    }

    #[test]
    fn a_staged_list_grows_with_the_chat_and_keeps_what_it_starts_with() {
        let shut = staged(everything(), Gates::default());
        let listed = names(&shut);
        // What lets an agent find each feature on its own is always there.
        for kept in [
            "read_chat",
            "browser_tabs",
            "browser_tab_open",
            "agents_harnesses",
            "agents_spawn",
            "notes__find",
        ] {
            assert!(listed.contains(&kept), "{kept} in {listed:?}");
        }
        assert!(!listed.contains(&"browser_click"), "{listed:?}");
        assert!(!listed.contains(&"agents_wait"), "{listed:?}");
        let browsing = staged(
            everything(),
            Gates {
                browser: true,
                ..Gates::default()
            },
        );
        assert!(names(&browsing).contains(&"browser_click"));
        assert!(!names(&browsing).contains(&"agents_wait"));
        let lead = staged(
            everything(),
            Gates {
                team: true,
                ..Gates::default()
            },
        );
        assert!(names(&lead).contains(&"agents_wait"));
        assert!(!names(&lead).contains(&"browser_click"));
        let all = staged(
            everything(),
            Gates {
                browser: true,
                team: true,
                ..Gates::default()
            },
        );
        assert_eq!(all.len(), everything().len());
        // A gate seen open stays open, whatever a later answer says.
        let open = Gates {
            browser: true,
            ..Gates::default()
        };
        assert_eq!(open.with(Gates::default()), open);
    }

    /// What each case costs in tool definitions and server instructions, per
    /// model request, as chars / 4 of the JSON the server sends. The numbers
    /// in docs/prompt-budget.md come from here (`cargo test -p
    /// openremote-daemon --lib what_a_chat_pays -- --nocapture`); the bounds
    /// keep them from creeping back up, with about 2 percent of room.
    #[test]
    fn what_a_chat_pays_per_request() {
        // `staged`: None for tools counted on top of a list.
        let cost = |tools: Vec<Value>, staged: Option<bool>| {
            let listed = serde_json::to_string(&json!({"tools": tools}))
                .unwrap()
                .len();
            let instructions = match staged {
                None => 0,
                Some(false) => INSTRUCTIONS.len(),
                Some(true) => STAGED_INSTRUCTIONS.len(),
            };
            (listed + instructions) / 4
        };
        let all = compact_everything();
        let unstaged = cost(unstaged_compact(all.clone()), Some(false));
        let plain = cost(staged(all.clone(), Gates::default()), Some(true));
        let browsing = cost(
            staged(
                all.clone(),
                Gates {
                    browser: true,
                    ..Gates::default()
                },
            ),
            Some(true),
        );
        // Claude Code where it sends every tool it is listed.
        let browsing_short = cost(
            staged(
                unstaged_compact(all.clone()),
                Gates {
                    browser: true,
                    short: true,
                    ..Gates::default()
                },
            ),
            Some(true),
        );
        let lead = cost(
            staged(
                all.clone(),
                Gates {
                    team: true,
                    ..Gates::default()
                },
            ),
            Some(true),
        );
        let mut worker_all = vec![tool(), show_tool()];
        worker_all.extend(crate::browser::tools::TOOLS.iter().map(|t| t.listing()));
        worker_all.extend(crate::team::listing_for(
            crate::supervisor::Offer {
                spawn: false,
                manage: false,
                report: true,
                sideways: false,
                read_only: false,
            },
            true,
        ));
        let worker = cost(staged(worker_all, Gates::default()), Some(true));
        let mut sideways_all = vec![tool(), show_tool()];
        sideways_all.extend(crate::browser::tools::TOOLS.iter().map(|t| t.listing()));
        sideways_all.extend(crate::team::listing_for(
            crate::supervisor::Offer {
                spawn: false,
                manage: false,
                report: true,
                sideways: true,
                read_only: false,
            },
            true,
        ));
        let worker_sideways = cost(
            staged(
                sideways_all,
                Gates {
                    sideways: true,
                    ..Gates::default()
                },
            ),
            Some(true),
        );
        let fixture_plugins: Vec<Value> = (0..32)
            .map(|i| {
                json!({
                    "name": format!("fixture{}__item{}", i / 8, i % 8),
                    "description": "A local fixture tool with a normal description",
                    "inputSchema": {"type": "object", "description": "schema ".repeat(135), "properties": {"input": {"type": "string"}}},
                    "annotations": {"readOnlyHint": i % 8 == 0}
                })
            })
            .collect();
        let compact_plugins_32 = cost(
            crate::plugin_runtime::catalog::listing(fixture_plugins, false),
            None,
        );
        let mut bot_all = staged(all.clone(), Gates::default());
        bot_all.extend(compact_bot_tools(a_bots_tools()).0);
        bot_all.push(schema_tool());
        let bot_session = cost(bot_all, Some(true));
        // Pi lists everything in full and shows the model only the entry
        // tools (`ENTRY_TOOLS` in openremote-pi's mcp-extension.js).
        let mut in_full = vec![tool(), show_tool()];
        in_full.extend(crate::browser::tools::TOOLS.iter().map(|t| t.listing()));
        in_full.extend(crate::team::full_listing(
            crate::supervisor::Offer {
                spawn: true,
                manage: true,
                report: false,
                sideways: false,
                read_only: false,
            },
            true,
        ));
        let on_demand_all = cost(in_full.clone(), Some(false));
        in_full.retain(|t| ON_DEMAND_ENTRY.contains(&t["name"].as_str().unwrap()));
        assert_eq!(in_full.len(), 6);
        let on_demand = cost(in_full, Some(false));
        println!(
            "MEASURE unstaged={unstaged} plain={plain} browsing={browsing} browsing_short={browsing_short} lead={lead} worker={worker} worker_sideways={worker_sideways} bot_session={bot_session} compact_plugins_32={compact_plugins_32} on_demand={on_demand} on_demand_all={on_demand_all} tools={}",
            all.len()
        );
        assert!(unstaged <= 1_527, "{unstaged}");
        assert!(plain <= 645, "{plain}");
        assert!(browsing <= 2_192, "{browsing}");
        assert!(browsing_short <= 1_512, "{browsing_short}");
        assert!(lead <= 645, "{lead}");
        assert!(worker <= 379, "{worker}");
        assert!(worker_sideways <= 712, "{worker_sideways}");
        assert!(bot_session <= 1_662, "{bot_session}");
        assert!(compact_plugins_32 <= 1_890, "{compact_plugins_32}");
        assert!(on_demand <= 1_364, "{on_demand}");
        assert!(on_demand_all <= 2_910, "{on_demand_all}");
    }

    #[test]
    fn a_plugins_tools_are_routed_before_openremotes_own() {
        assert_eq!(route("agents__spawn"), Route::Plugin);
        assert_eq!(route("browser__click"), Route::Plugin);
        assert_eq!(route("browser-click"), Route::Plugin);
        assert_eq!(route("plugin_tool_info"), Route::Plugin);
        assert_eq!(route("agents_spawn"), Route::Agents);
        assert_eq!(route("browser_click"), Route::Browser);
        assert_eq!(route("bot_memory_search"), Route::Bots);
        for bot_tool in [
            "message_bot",
            "ask_person",
            "manage_memory",
            "create_routine",
            "list_routines",
            "complete_goal",
            "artifact_create",
            "artifact_read",
            "artifact_edit",
            "artifact_patch",
            "artifact_list",
            "search_tools",
        ] {
            assert_eq!(route(bot_tool), Route::Bots, "{bot_tool}");
        }
        assert_eq!(route("read_chat"), Route::ReadChat);
        assert_eq!(route("show"), Route::Show);
        assert_eq!(route("notes__show"), Route::Plugin);
        assert_eq!(route(SCHEMA_TOOL), Route::Schema);
        assert_eq!(route("rm_rf"), Route::Unknown);
        // No built-in tool name carries `__`, so none is routed to plugins,
        // and each reaches its own route.
        let builtin = std::iter::once(tool()["name"].as_str().unwrap().to_string())
            .chain(std::iter::once(SCHEMA_TOOL.to_string()))
            .chain(
                crate::browser::tools::TOOLS
                    .iter()
                    .map(|t| t.name.to_string()),
            )
            .chain(crate::team::TOOLS.iter().map(|t| t.name.to_string()))
            .chain(
                crate::team::COMPACT_TOOLS
                    .iter()
                    .map(|t| t.name.to_string()),
            );
        for name in builtin {
            assert!(!name.contains("__") && !name.contains('-'), "{name}");
            assert_ne!(route(&name), Route::Plugin, "{name}");
            assert_ne!(route(&name), Route::Unknown, "{name}");
        }
    }

    /// A call the daemon has not answered when its time is up may still be
    /// under way there (a worker still starting): the agent is told so, and
    /// where to look, rather than that OpenRemote cannot be reached.
    #[tokio::test]
    async fn a_call_that_outlasts_its_limit_may_still_complete() {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        // Accepts every request and never answers one.
        let held = tokio::spawn(async move {
            let mut open = Vec::new();
            while let Ok((socket, _)) = listener.accept().await {
                open.push(socket);
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let config = Config {
            session: "s1".into(),
            port,
            data_dir: dir.path().to_path_buf(),
            staged: false,
            on_demand: false,
            bot_tools_only: false,
            http: openremote_cloud::https::Http::new(),
        };
        let limit = std::time::Duration::from_secs(1);
        let text = |answer: &Value| answer["content"][0]["text"].as_str().unwrap().to_string();
        let spawn = json!({"name": "agents_act", "arguments": {"action": "spawn"}});
        let answer = call_daemon_within(&config, "t", "agents", &spawn, limit).await;
        assert_eq!(answer["isError"], true, "{answer}");
        assert_eq!(
            text(&answer),
            "agents_act outlasted 1 s and may still complete; check with agents_query list before calling it again."
        );
        let classic = json!({"name": "agents_spawn", "arguments": {}});
        let answer = call_daemon_within(&config, "t", "agents", &classic, limit).await;
        assert!(text(&answer).ends_with("check with agents_list before calling it again."));
        let click = json!({"name": "browser_click", "arguments": {}});
        let answer = call_daemon_within(&config, "t", "browser", &click, limit).await;
        assert_eq!(
            text(&answer),
            "browser_click outlasted 1 s and may still complete."
        );
        held.abort();
    }

    /// A family of tools the daemon failed to send (it was restarting) is
    /// asked for once more: an App that lists once at its start would go
    /// without it for the chat's whole life.
    #[tokio::test]
    async fn a_tool_list_the_daemon_failed_to_send_is_asked_for_again() {
        use tokio::io::AsyncReadExt;
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let served = tokio::spawn(async move {
            drop(listener.accept().await.unwrap());
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut asked = Vec::new();
            let mut buf = [0u8; 1024];
            while !asked.windows(4).any(|w| w == b"\r\n\r\n") {
                let n = socket.read(&mut buf).await.unwrap();
                assert!(n > 0, "the request ended early");
                asked.extend_from_slice(&buf[..n]);
            }
            let body = r#"{"tools":[{"name":"browser_tabs"}]}"#;
            let answer = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(answer.as_bytes()).await.unwrap();
        });
        let dir = tempfile::tempdir().unwrap();
        let config = Config {
            session: "s1".into(),
            port,
            data_dir: dir.path().to_path_buf(),
            staged: false,
            on_demand: false,
            bot_tools_only: false,
            http: openremote_cloud::https::Http::new(),
        };
        let tools = browser_tools(&config, "t").await;
        assert_eq!(names(&tools), ["browser_tabs"]);
        served.await.unwrap();
    }

    #[tokio::test]
    async fn a_limited_bot_has_no_tool_that_acts_outside_its_folder() {
        for (staged, on_demand) in [(false, false), (false, true), (true, false)] {
            let (port, _) = a_daemon_that_lists().await;
            let (mut server, _dir) = server_at(port, staged, on_demand);
            server.config.bot_tools_only = true;
            let listed = server.list().await;
            for name in names(listed["tools"].as_array().unwrap()) {
                assert!(
                    matches!(route(name), Route::Bots | Route::Schema | Route::ReadChat),
                    "{name}"
                );
            }
            // Asked for by name, it is refused before the daemon hears of it.
            for name in [
                "agents_act",
                "agents_spawn",
                "browser_click",
                "show",
                "x__run",
                "y",
            ] {
                let answer = call(&server.config, "t", &json!({"name": name})).await;
                assert_eq!(answer["isError"], true, "{name}");
                let text = answer["content"][0]["text"].as_str().unwrap();
                assert!(text.contains("limited to its folder"), "{text}");
            }
        }
        let args = ["--session", "s", "--port", "1", "--data-dir", "d"];
        let mut args: Vec<String> = args.map(String::from).to_vec();
        assert!(!parse(&args).unwrap().bot_tools_only);
        args.push(crate::supervisor::folder_limit::BOT_TOOLS_ONLY.into());
        assert!(parse(&args).unwrap().bot_tools_only);
    }

    /// An App that loads tools on demand reads each in full from the list
    /// itself, so there is nothing to look up.
    #[tokio::test]
    async fn an_app_that_loads_tools_on_demand_is_listed_each_in_full() {
        let (port, asked) = a_daemon_that_lists().await;
        let (server, _dir) = server_at(port, false, true);
        let listed = server.list().await;
        let tools = listed["tools"].as_array().unwrap();
        assert!(!names(tools).contains(&SCHEMA_TOOL));
        let click = tools.iter().find(|t| t["name"] == "browser_click").unwrap();
        assert!(click["inputSchema"].get("additionalProperties").is_none());
        assert!(
            !click["inputSchema"]["properties"]
                .as_object()
                .unwrap()
                .is_empty()
        );
        let asked = asked.lock().unwrap();
        for path in [
            "/sessions/s1/agents/tools?full=true",
            "/sessions/s1/plugins/tools?full=true",
        ] {
            assert!(asked.iter().any(|p| p == path), "{path} in {asked:?}");
        }
    }

    /// A staged chat is listed the browser in full, and in short where the
    /// daemon says that its App sends every tool with every request.
    #[tokio::test]
    async fn a_staged_chat_is_listed_the_browser_in_short_where_every_tool_is_sent() {
        for short in [false, true] {
            let (port, _) = a_daemon_that_lists().await;
            let (server, _dir) = server_at(port, true, false);
            server.seen().open = Gates {
                browser: true,
                short,
                ..Gates::default()
            };
            let listed = server.list().await;
            let tools = listed["tools"].as_array().unwrap();
            let named = |name: &str| tools.iter().filter(|t| t["name"] == name).count();
            // The bot tools of this daemon are in short either way.
            assert_eq!(named(SCHEMA_TOOL), 1);
            assert_eq!(named("browser_click"), 1);
            let click = tools.iter().find(|t| t["name"] == "browser_click").unwrap();
            assert_eq!(click["inputSchema"]["properties"].is_null(), short);
        }
    }

    #[test]
    fn a_short_description_is_the_first_sentence_whole() {
        assert_eq!(
            short_prefix("Read it, e.g. a page. Then act.", 44),
            "Read it, e.g. a page"
        );
        assert_eq!(short_prefix("Close a tab.", 44), "Close a tab");
        let cut = short_prefix("Move the pointer over an élément to show its menu", 28);
        assert!(cut.ends_with("...") && cut.len() <= 28, "{cut}");
    }

    fn server_at(port: u16, staged: bool, on_demand: bool) -> (Server, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let (out, _) = mpsc::unbounded_channel();
        let server = Server {
            config: Config {
                session: "s1".into(),
                port,
                data_dir: dir.path().to_path_buf(),
                staged,
                on_demand,
                bot_tools_only: false,
                http: openremote_cloud::https::Http::new(),
            },
            token: "t".into(),
            seen: Mutex::new(Seen {
                open: Gates::default(),
                listed: None,
            }),
            out,
        };
        (server, dir)
    }

    #[test]
    fn every_app_is_told_what_the_server_holds() {
        for (staged, on_demand) in [(false, false), (false, true), (true, false)] {
            let (server, _dir) = server_at(1, staged, on_demand);
            let hello = server.hello(&Value::Null);
            let said = hello["instructions"].as_str().unwrap();
            for part in ["the user's browser", "worker agents"] {
                assert!(said.contains(part), "{part} in {said}");
            }
            // An App that searches for tools has only this to go by.
            for part in ["browser_*", "read_chat", "agents_*"] {
                assert_eq!(said.contains(part), !staged, "{part} in {said}");
            }
            assert_eq!(said.contains("can add tools"), staged, "{said}");
        }
    }

    #[test]
    fn sizes_count_what_the_model_reads() {
        let listed = json!({"tools": [{"name": "read_chat"}, {"name": "browser_click"}]});
        let (all, _dir) = server_at(1, false, false);
        let (deferred, _dir) = server_at(1, false, true);
        assert_eq!(listed_size(&deferred.config, &listed), 20);
        assert_eq!(listed_size(&all.config, &listed), 44);
        let result = json!({"content": [
            {"type": "text", "text": "héllo"},
            {"type": "image", "data": "x".repeat(500)},
            {"type": "text", "text": "!"}
        ]});
        assert_eq!(result_size(&result), 6);
    }

    /// A size goes to the chat's own record, and one that cannot is dropped
    /// without a word.
    #[tokio::test]
    async fn sizes_are_reported_to_the_daemon_and_a_failure_is_ignored() {
        use tokio::io::AsyncReadExt;
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let heard = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut asked = String::new();
            let mut buf = [0u8; 1024];
            while !asked.ends_with('}') {
                let n = socket.read(&mut buf).await.unwrap();
                assert!(n > 0, "the request ended early");
                asked.push_str(&String::from_utf8_lossy(&buf[..n]));
            }
            socket
                .write_all(b"HTTP/1.1 204 No Content\r\nconnection: close\r\n\r\n")
                .await
                .unwrap();
            asked
        });
        let (server, _dir) = server_at(port, false, false);
        report_size(&server, "tool_result", 0).await;
        report_size(&server, "tool_result", 12).await;
        let asked = heard.await.unwrap();
        assert!(
            asked.starts_with("POST /sessions/s1/added-context "),
            "{asked}"
        );
        assert!(asked.ends_with(r#"{"tool_result":12}"#), "{asked}");
        report_size(&server, "tool_list", 5).await;
    }

    #[test]
    fn only_a_wait_for_workers_is_held_past_the_usual_limit() {
        let call =
            |name: &str, action: &str| json!({"name": name, "arguments": {"action": action}});
        assert!(waits_for_workers(&call("agents_query", "wait")));
        assert!(waits_for_workers(&json!({"name": "agents_wait"})));
        for other in [
            call("agents_query", "list"),
            call("agents_act", "spawn"),
            call("browser_wait", "wait"),
            json!({"name": "agents_query"}),
        ] {
            assert!(!waits_for_workers(&other), "{other}");
        }
    }

    #[test]
    fn a_change_to_the_team_runs_to_its_end_and_the_rest_is_dropped() {
        for name in [
            "agents_act",
            "agents_spawn",
            "agents_message",
            "agents_stop",
            "agents_report",
        ] {
            assert!(changes_the_team(name), "{name}");
        }
        for name in [
            "agents_query",
            "agents_wait",
            "agents_list",
            "agents_read",
            "agents_harnesses",
            "browser_click",
            "notes__find",
            "read_chat",
        ] {
            assert!(!changes_the_team(name), "{name}");
        }
    }

    #[test]
    fn unstaged_browser_compression_preserves_entry_tools_and_read_annotations() {
        let raw: Vec<Value> = crate::browser::tools::TOOLS
            .iter()
            .map(|t| t.listing())
            .collect();
        let (compact, compressed_any) = compact_browser_tools(raw.clone());
        assert!(compressed_any);
        assert_eq!(compact.len(), raw.len());
        let tabs = compact
            .iter()
            .find(|t| t["name"] == "browser_tabs")
            .expect("browser_tabs kept");
        assert!(tabs["inputSchema"]["properties"]["select"].is_object());
        let click = compact
            .iter()
            .find(|t| t["name"] == "browser_click")
            .expect("browser_click kept");
        assert_eq!(click["annotations"]["readOnlyHint"], false);
        assert_eq!(click["inputSchema"]["additionalProperties"], true);
        // The arguments are named where the schema that lists them is not.
        let about = click["description"].as_str().unwrap();
        assert_eq!(
            about,
            "Click an element (ref, button?: left|right|middle, double?)"
        );
        // Every short description is a whole sentence.
        for tool in &compact {
            let about = tool["description"].as_str().unwrap();
            assert!(!about.contains("..."), "{about}");
        }
        // What the names alone would get wrong is said in it.
        for (name, part) in [
            ("browser_wait", "for gone to go"),
            ("browser_type", "clear false adds to it"),
            ("browser_logs", "New console messages"),
        ] {
            let tool = compact.iter().find(|t| t["name"] == name).unwrap();
            let about = tool["description"].as_str().unwrap();
            assert!(about.contains(part), "{about}");
        }
        let snap = compact
            .iter()
            .find(|t| t["name"] == "browser_snapshot")
            .expect("browser_snapshot kept");
        assert_eq!(snap["annotations"]["readOnlyHint"], true);
    }

    /// What a bot's chat really lists, with a bot it may hand work to.
    fn a_bots_tools() -> Vec<Value> {
        crate::bots::mcp::tool_schemas_for_bot(
            openremote_bots::BriefConstraints::for_mode(
                openremote_bots::BriefMode::Interactive,
                openremote_bots::MemoryMode::Openremote,
            ),
            crate::bots::mcp::BotToolGates {
                has_delegation: true,
                enable_artifacts: true,
                enable_routines: true,
                enable_memory_v2: true,
            },
        )
    }

    /// Answers every request for a list of tools, and says which were made.
    async fn a_daemon_that_lists() -> (u16, Arc<Mutex<Vec<String>>>) {
        use tokio::io::AsyncReadExt;
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let heard = Arc::clone(&asked);
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut head = Vec::new();
                let mut buf = [0u8; 1024];
                while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                    let n = socket.read(&mut buf).await.unwrap();
                    head.extend_from_slice(&buf[..n]);
                }
                let head = String::from_utf8_lossy(&head).into_owned();
                let path = head.split(' ').nth(1).unwrap().to_string();
                let tools: Vec<Value> = if path == "/browser/tools" {
                    crate::browser::tools::TOOLS
                        .iter()
                        .map(|t| t.listing())
                        .collect()
                } else if path == "/sessions/s1/bots/tools" {
                    a_bots_tools()
                } else {
                    Vec::new()
                };
                heard.lock().unwrap().push(path);
                let body = json!({"tools": tools}).to_string();
                let answer = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                socket.write_all(answer.as_bytes()).await.unwrap();
            }
        });
        (port, asked)
    }

    /// A tool in short is never listed without the way to look it up.
    #[tokio::test]
    async fn a_bots_tool_in_short_can_be_looked_up() {
        let (port, _asked) = a_daemon_that_lists().await;
        for staged in [true, false] {
            let (server, _dir) = server_at(port, staged, false);
            let listed = server.list().await;
            let tools = listed["tools"].as_array().unwrap();
            let lookups = names(tools).iter().filter(|n| **n == SCHEMA_TOOL).count();
            assert_eq!(lookups, 1, "{listed}");
            let edit = tools.iter().find(|t| t["name"] == "artifact_edit").unwrap();
            assert_eq!(edit["inputSchema"]["additionalProperties"], true);
            let asked = json!({"name": SCHEMA_TOOL, "arguments": {"name": "artifact_edit"}});
            let answer = call(&server.config, &server.token, &asked).await;
            assert!(answer.get("isError").is_none(), "{answer}");
            let text = answer["content"][0]["text"].as_str().unwrap();
            let whole: Value = serde_json::from_str(text).unwrap();
            let edits = &whole["inputSchema"]["properties"]["edits"];
            assert!(
                edits["items"]["properties"]["old_text"].is_object(),
                "{whole}"
            );
        }
    }

    #[test]
    fn a_bots_long_tools_are_listed_in_short_with_what_a_call_needs() {
        let raw = a_bots_tools();
        let (compact, short) = compact_bot_tools(raw.clone());
        assert!(short);
        assert_eq!(names(&compact), names(&raw));
        for (listed, whole) in compact.iter().zip(&raw) {
            let name = whole["name"].as_str().unwrap();
            assert_eq!(listed["annotations"], whole["annotations"], "{name}");
            let about = listed["description"].as_str().unwrap();
            assert!(!about.contains("..."), "{about}");
            if !crate::bots::mcp::SHORT_TOOLS.contains(&name) {
                assert_eq!(listed, whole);
                continue;
            }
            for argument in whole["inputSchema"]["properties"]
                .as_object()
                .unwrap()
                .keys()
            {
                assert!(about.contains(argument.as_str()), "{argument} in {about}");
            }
        }
        // What Pi shows from the start (`ENTRY_TOOLS`) is in full everywhere.
        for entry in [
            "ask_person",
            "message_bot",
            "bot_memory_append",
            "bot_memory_read",
        ] {
            assert!(!crate::bots::mcp::SHORT_TOOLS.contains(&entry), "{entry}");
        }
        let about = |name: &str| {
            let tool = compact.iter().find(|t| t["name"] == name).unwrap();
            tool["description"].as_str().unwrap().to_string()
        };
        assert!(
            about("artifact_edit")
                .ends_with("(artifact_id, if_version, edits: [{old_text, new_text}])")
        );
        // A refused call sends the whole content again: every kind is listed
        // with what it holds.
        for kind in [
            "document",
            "slides",
            "dashboard",
            "sheet",
            "diagram",
            "page",
        ] {
            assert!(about("artifact_create").contains(&format!("{kind} {{")));
        }
        // Without the owner's words a fact they asked for waits for a review.
        assert!(about("manage_memory").contains("unless user_message quotes their request"));
        assert!(!compact_bot_tools(Vec::new()).1);
    }
}

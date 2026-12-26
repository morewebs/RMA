//! A private launch profile behind the same stdio interface for every App.
//! Neither the App's command line nor the public server list contains credentials.
use openremote_core::{McpConnection, McpServerEntry, Store, fsx};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::ExitCode,
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader, Lines},
    sync::Mutex,
    time::timeout,
};

mod transport;
use transport::Transport;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[derive(Deserialize, Serialize)]
pub struct Config {
    #[serde(flatten)]
    pub settings: McpConnection,
    #[serde(default)]
    values: BTreeMap<String, String>,
}

pub(crate) fn config_path(dir: &Path, id: &str) -> PathBuf {
    dir.join("mcp-connections")
        .join(format!("{:x}.json", Sha256::digest(id)))
}

impl Config {
    pub fn validate(&self, command: &str) -> std::result::Result<(), &'static str> {
        let c = &self.settings;
        if !(1..=3600000).contains(&c.timeout_ms)
            || !matches!(c.transport.as_str(), "stdio" | "http" | "sse")
        {
            return Err("Choose a valid connection type and timeout.");
        }
        if let Some(version) = &c.protocol {
            if c.transport == "sse"
                || !matches!(
                    version.as_str(),
                    "2024-11-05" | "2025-03-26" | "2025-06-18" | "2025-11-25"
                )
            {
                return Err("Unsupported protocol version.");
            }
        }
        if c.publish && c.project.is_none() {
            return Err("Choose a project.");
        }
        if command.contains('\0') || c.args.iter().any(|s| s.contains('\0')) {
            return Err("Invalid command or arguments.");
        }
        if c.transport != "stdio" {
            let url = reqwest::Url::parse(command).map_err(|_| "Invalid server URL.")?;
            if !matches!(url.scheme(), "http" | "https")
                || !url.username().is_empty()
                || url.password().is_some()
                || url.fragment().is_some()
                || url.query().is_some()
                || !c.args.is_empty()
            {
                return Err(
                    "Use an HTTP or HTTPS endpoint without credentials, query or fragment. Put keys in headers.",
                );
            }
        }
        let mut names = std::collections::HashSet::new();
        for (name, value) in &self.values {
            if !names.insert(name.to_ascii_lowercase()) {
                return Err("Duplicate variable or header.");
            }
            if c.transport == "stdio" {
                if name.is_empty()
                    || name.starts_with(|c: char| c.is_ascii_digit())
                    || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                    || value.contains('\0')
                {
                    return Err("Invalid environment variable.");
                }
            } else {
                let key = reqwest::header::HeaderName::from_bytes(name.as_bytes())
                    .map_err(|_| "Invalid header name.")?;
                if matches!(
                    key.as_str(),
                    "host"
                        | "connection"
                        | "transfer-encoding"
                        | "content-length"
                        | "accept"
                        | "content-type"
                        | "mcp-session-id"
                        | "mcp-protocol-version"
                ) || reqwest::header::HeaderValue::from_str(value).is_err()
                {
                    return Err("Reserved header name or invalid value.");
                }
            }
        }
        Ok(())
    }

    pub(crate) fn save(
        &self,
        store: &Store,
        server: &McpServerEntry,
    ) -> std::result::Result<Vec<PathBuf>, String> {
        use crate::plugin_runtime::scope::{project_folder, repo_path};
        use std::io::Write;
        let folder = self
            .settings
            .project
            .map(|id| project_folder(store, id).ok_or("Project no longer available."))
            .transpose()?;
        let private = config_path(store.dir(), &server.id);
        let bytes = serde_json::to_vec(&(&server.command, self)).map_err(|e| e.to_string())?;
        fsx::create_private_dir(private.parent().unwrap())
            .and_then(|_| fsx::write_private(&private, &bytes))
            .map_err(|e| e.to_string())?;
        let mut paths = vec![private];
        if self.settings.publish {
            let export = || -> std::result::Result<PathBuf, String> {
                let root = folder.as_ref().ok_or("Missing project.")?;
                let name = format!("{}.json", server.id.split('@').next().unwrap());
                let path = repo_path(root, &[".openremote", "mcp", &name])?;
                let mut public = json!({"name":server.name,"detail":server.detail,"command":server.command,
                    "connection":self.settings,"required":self.values.keys().collect::<Vec<_>>()});
                public["connection"]["project"] = Value::Null;
                public["connection"]["publish"] = false.into();
                std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
                let mut file = std::fs::File::create_new(&path).map_err(|e| e.to_string())?;
                if let Err(e) =
                    file.write_all(serde_json::to_string_pretty(&public).unwrap().as_bytes())
                {
                    drop(file);
                    let _ = std::fs::remove_file(&path);
                    return Err(e.to_string());
                }
                Ok(path)
            };
            match export() {
                Ok(path) => paths.push(path),
                Err(e) => {
                    let _ = std::fs::remove_file(&paths[0]);
                    return Err(e);
                }
            }
        }
        Ok(paths)
    }
}

// One outstanding transaction per upstream session. Each downstream client
// initializes independently and receives its own request id on the cached reply.
struct Session {
    command: String,
    config: Config,
    upstream: Option<Transport>,
    /// The initialize a client introduced itself with. An upstream opened
    /// again (after a failure, or by a bridge that took the session over)
    /// is introduced to with it first: the clients did it once and will not
    /// again.
    hello: Option<Value>,
    init: Option<Value>,
    /// A client said `notifications/initialized`.
    ready: bool,
    /// The upstream open now was told so.
    told: bool,
}

impl Session {
    fn new(command: String, config: Config) -> Self {
        Self {
            command,
            config,
            upstream: None,
            hello: None,
            init: None,
            ready: false,
            told: false,
        }
    }

    async fn exchange(&mut self, mut msg: Value) -> Result<Option<Value>> {
        let init = msg["method"] == "initialize";
        let ready = msg["method"] == "notifications/initialized";
        if init {
            if let Some(mut cached) = self.init.clone() {
                cached["id"] = msg["id"].clone();
                return Ok(Some(cached));
            }
            if let Some(version) = &self.config.settings.protocol {
                msg["params"]["protocolVersion"] = json!(version);
            }
        }
        if ready {
            self.ready = true;
        }
        if self.upstream.is_none() {
            let mut upstream = Transport::open(&self.command, &self.config).await?;
            self.told = false;
            if !init {
                self.introduce(&mut upstream).await?;
            }
            self.upstream = Some(upstream);
        }
        if ready && self.told {
            return Ok(None);
        }
        let response = self.upstream.as_mut().unwrap().exchange(&msg).await?;
        if init && response.as_ref().is_some_and(|v| v.get("result").is_some()) {
            self.init = response.clone();
            self.hello = Some(msg);
        }
        if ready {
            self.told = true;
        }
        Ok(response)
    }

    /// Bring a newly opened upstream to where the clients left the last
    /// one: introduced to, and told so when they said it.
    async fn introduce(&mut self, upstream: &mut Transport) -> Result<()> {
        let Some(hello) = &self.hello else {
            return Ok(());
        };
        let reply = upstream.exchange(hello).await?;
        if !reply.as_ref().is_some_and(|v| v.get("result").is_some()) {
            return Err("Server refused to initialize".into());
        }
        self.init = reply;
        if self.ready {
            upstream
                .exchange(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
                .await?;
            self.told = true;
        }
        Ok(())
    }
}
type Shared = Arc<Mutex<Session>>;

async fn serve<R: AsyncBufRead + Unpin>(
    mut lines: Lines<R>,
    mut out: impl AsyncWrite + Unpin,
    session: Shared,
) -> Result<()> {
    while let Some(line) = lines.next_line().await? {
        let msg: Value = serde_json::from_str(&line)?;
        if !msg.is_object() {
            return Err("Invalid MCP message".into());
        }
        let id = msg.get("id").cloned();
        let mut state = session.lock().await;
        let duration = Duration::from_millis(state.config.settings.timeout_ms);
        let reply = match timeout(duration, state.exchange(msg)).await {
            Ok(Ok(response)) => response,
            failure => {
                // The next request opens the upstream again, introducing
                // the clients to it before it goes.
                state.upstream = None;
                let reason = if failure.is_err() {
                    "MCP request timed out"
                } else {
                    "MCP connection failed"
                };
                id.map(
                    |id| json!({"jsonrpc":"2.0","id":id,"error":{"code":-32000,"message":reason}}),
                )
            }
        };
        drop(state);
        if let Some(reply) = reply {
            out.write_all(format!("{reply}\n").as_bytes()).await?;
            out.flush().await?;
        }
    }
    Ok(())
}

/// The App on this bridge's stdio: one reader for the life of the process,
/// whichever bridge serves the session, and how the App introduced itself.
struct Client {
    lines: Lines<BufReader<tokio::io::Stdin>>,
    hello: Option<Value>,
    ready: bool,
}

impl Client {
    fn new() -> Self {
        Self {
            lines: BufReader::new(tokio::io::stdin()).lines(),
            hello: None,
            ready: false,
        }
    }

    /// Note what a line from the App says about its introduction.
    fn heard(&mut self, msg: &Value) {
        if msg["method"] == "initialize" && self.hello.is_none() {
            self.hello = Some(msg.clone());
        }
        if msg["method"] == "notifications/initialized" {
            self.ready = true;
        }
    }
}

/// How following a session's leader ended.
enum Followed {
    /// The App closed its side: this bridge is done.
    AppLeft,
    /// The leader went: the session is elected again.
    LeaderLeft,
}

/// The id of the introduction a follower makes for its App to a new leader,
/// whose answer the App, introduced long ago, must not see.
const HELLO_AGAIN: &str = "openremote-bridge-hello";

/// Relay the App's lines to the leader and the leader's back. Requests the
/// leader took and never answered when it went are answered with an error,
/// so the App asks again instead of waiting forever.
async fn follow(socket: tokio::net::TcpStream, key: &str, app: &mut Client) -> Result<Followed> {
    let (read, mut write) = socket.into_split();
    let mut upstream = BufReader::new(read).lines();
    let mut stdout = tokio::io::stdout();
    let greet = async {
        write.write_all(key.as_bytes()).await?;
        // A leader that took the session over has not met this App.
        if let Some(hello) = &app.hello {
            let mut again = hello.clone();
            again["id"] = json!(HELLO_AGAIN);
            write.write_all(format!("{again}\n").as_bytes()).await?;
            if app.ready {
                let ready = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
                write.write_all(format!("{ready}\n").as_bytes()).await?;
            }
        }
        Ok::<_, std::io::Error>(())
    };
    // A leader on its way out can still take the connection for a moment.
    if greet.await.is_err() {
        return Ok(Followed::LeaderLeft);
    }
    let mut pending: Vec<Value> = Vec::new();
    let left = loop {
        tokio::select! {
            line = app.lines.next_line() => {
                let Some(line) = line? else { return Ok(Followed::AppLeft) };
                if let Ok(msg) = serde_json::from_str::<Value>(&line) {
                    app.heard(&msg);
                    if let (Some(id), true) = (msg.get("id"), msg.get("method").is_some()) {
                        pending.push(id.clone());
                    }
                }
                if write.write_all(format!("{line}\n").as_bytes()).await.is_err() {
                    break Followed::LeaderLeft;
                }
            }
            line = upstream.next_line() => {
                let Ok(Some(line)) = line else { break Followed::LeaderLeft };
                if let Ok(msg) = serde_json::from_str::<Value>(&line) {
                    if msg["id"] == HELLO_AGAIN {
                        continue;
                    }
                    if let Some(id) = msg.get("id") {
                        pending.retain(|p| p != id);
                    }
                }
                stdout.write_all(format!("{line}\n").as_bytes()).await?;
                stdout.flush().await?;
            }
        }
    };
    for id in pending {
        let error = json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32000, "message": "The shared MCP server restarted; try again"}});
        stdout.write_all(format!("{error}\n").as_bytes()).await?;
    }
    stdout.flush().await?;
    Ok(left)
}

// A project-specific lock elects the first bridge. Its upstream lives until
// the final App disconnects. Only holders of the private rendezvous key join.
// When the leader goes (its chat stopped), the bridges that followed it
// elect a new one among themselves and carry on.
async fn shared(path: &Path, command: String, config: Config) -> Result<()> {
    use tokio::net::TcpStream;
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path.with_extension("lock"))?;
    let mut app = Client::new();
    loop {
        let mut retries = 50;
        let followed = loop {
            match fs2::FileExt::try_lock_exclusive(&lock) {
                Ok(()) => break None,
                Err(e) if e.raw_os_error() == fs2::lock_contended_error().raw_os_error() => {
                    let connect = async {
                        let data = std::fs::read(path)?;
                        let (port, key) = serde_json::from_slice::<(u16, String)>(&data)?;
                        let socket = TcpStream::connect(("127.0.0.1", port)).await?;
                        Ok::<_, std::io::Error>((socket, key))
                    };
                    if let Ok((socket, key)) = connect.await {
                        break Some(follow(socket, &key, &mut app).await?);
                    }
                    retries -= 1;
                    if retries == 0 {
                        return Err("Shared session unavailable".into());
                    }
                    tokio::time::sleep(Duration::from_millis(40)).await;
                }
                Err(e) => return Err(e.into()),
            }
        };
        match followed {
            Some(Followed::AppLeft) => return Ok(()),
            Some(Followed::LeaderLeft) => continue,
            None => break,
        }
    }
    let mut session = Session::new(command, config);
    session.hello = app.hello.take();
    session.ready = app.ready;
    lead(path, lock, app.lines, Arc::new(Mutex::new(session))).await
}

/// Serve the session for this bridge's App and every follower that joins,
/// until the last of them is gone.
async fn lead(
    path: &Path,
    lock: std::fs::File,
    lines: Lines<BufReader<tokio::io::Stdin>>,
    session: Shared,
) -> Result<()> {
    use tokio::net::TcpListener;
    let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let key = uuid::Uuid::new_v4().to_string();
    fsx::write_private(
        path,
        &serde_json::to_vec(&(listener.local_addr()?.port(), &key))?,
    )?;
    let mut clients = tokio::task::JoinSet::new();
    clients.spawn(serve(lines, tokio::io::stdout(), session.clone()));
    while !clients.is_empty() {
        tokio::select! {
            _=clients.join_next()=>{},
            accepted=listener.accept()=>{
                let (mut socket,_)=accepted?;
                let key=key.clone();
                let session=session.clone();
                clients.spawn(async move {
                    use tokio::io::AsyncReadExt;
                    let mut buf=[0;36];
                    timeout(Duration::from_secs(2),socket.read_exact(&mut buf)).await??;
                    if buf!=key.as_bytes(){return Err("Invalid session key".into())}
                    let (read,write)=socket.into_split();
                    serve(BufReader::new(read).lines(),write,session).await
                });
            }
        }
    }
    let _ = std::fs::remove_file(path);
    drop(lock);
    Ok(())
}

async fn start(args: &[String]) -> Result<()> {
    let [file, project] = args else {
        return Err("Missing server profile".into());
    };
    let path = Path::new(file);
    let (command, config): (String, Config) = serde_json::from_slice(&std::fs::read(path)?)?;
    config.validate(&command)?;
    let share = config.settings.share && project != "isolated";
    if share {
        let key = format!("{:x}", Sha256::digest(project));
        shared(
            &path.with_extension(format!("{key}.session")),
            command,
            config,
        )
        .await
    } else {
        let session = Arc::new(Mutex::new(Session::new(command, config)));
        let lines = BufReader::new(tokio::io::stdin()).lines();
        serve(lines, tokio::io::stdout(), session).await
    }
}

pub async fn run(args: &[String]) -> ExitCode {
    if start(args).await.is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The bridge of a chat that goes can still accept for a moment. The one
    /// that joined it then elects again; it must not end with it.
    #[tokio::test]
    async fn a_leader_that_goes_during_the_greeting_has_left() {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let mut socket = tokio::net::TcpStream::connect(listener.local_addr().unwrap())
            .await
            .unwrap();
        // Nothing can be written any more, as after the leader's reset.
        socket.shutdown().await.unwrap();
        let ended = follow(socket, "key", &mut Client::new()).await.unwrap();
        assert!(matches!(ended, Followed::LeaderLeft));
    }
}

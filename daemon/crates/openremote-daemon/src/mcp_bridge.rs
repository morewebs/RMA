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
    io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader},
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
    init: Option<Value>,
    initialized: bool,
}

impl Session {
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
        if ready && self.initialized {
            return Ok(None);
        }
        if self.upstream.is_none() {
            self.upstream = Some(Transport::open(&self.command, &self.config).await?);
        }
        let response = self.upstream.as_mut().unwrap().exchange(&msg).await?;
        if init && response.as_ref().is_some_and(|v| v.get("result").is_some()) {
            self.init = response.clone();
        }
        if ready {
            self.initialized = true
        }
        Ok(response)
    }
}
type Shared = Arc<Mutex<Session>>;

async fn serve(
    reader: impl AsyncRead + Unpin,
    mut out: impl AsyncWrite + Unpin,
    session: Shared,
) -> Result<()> {
    let mut lines = BufReader::new(reader).lines();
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
                state.upstream = None;
                state.init = None;
                state.initialized = false;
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

// A project-specific lock elects the first bridge. Its upstream lives until
// the final App disconnects. Only holders of the private rendezvous key join.
async fn shared(path: &Path, session: Shared) -> Result<()> {
    use tokio::net::{TcpListener, TcpStream};
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path.with_extension("lock"))?;
    let mut retries = 50;
    loop {
        match fs2::FileExt::try_lock_exclusive(&lock) {
            Ok(()) => break,
            Err(e) if e.raw_os_error() == fs2::lock_contended_error().raw_os_error() => {
                let connect = async {
                    let data = std::fs::read(path)?;
                    let (port, key) = serde_json::from_slice::<(u16, String)>(&data)?;
                    let socket = TcpStream::connect(("127.0.0.1", port)).await?;
                    Ok::<_, std::io::Error>((socket, key))
                };
                if let Ok((mut socket, key)) = connect.await {
                    socket.write_all(key.as_bytes()).await?;
                    let (mut read, mut write) = socket.into_split();
                    let mut stdin = tokio::io::stdin();
                    let mut stdout = tokio::io::stdout();
                    tokio::select! {
                        result=tokio::io::copy(&mut stdin,&mut write)=>{result?;},
                        result=tokio::io::copy(&mut read,&mut stdout)=>{result?;},
                    }
                    return Ok(());
                }
                retries -= 1;
                if retries == 0 {
                    return Err("Shared session unavailable".into());
                }
                tokio::time::sleep(Duration::from_millis(40)).await;
                continue;
            }
            Err(e) => return Err(e.into()),
        }
    }
    let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let key = uuid::Uuid::new_v4().to_string();
    fsx::write_private(
        path,
        &serde_json::to_vec(&(listener.local_addr()?.port(), &key))?,
    )?;
    let mut clients = tokio::task::JoinSet::new();
    clients.spawn(serve(
        tokio::io::stdin(),
        tokio::io::stdout(),
        session.clone(),
    ));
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
                    serve(read,write,session).await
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
    let session = Arc::new(Mutex::new(Session {
        command,
        config,
        upstream: None,
        init: None,
        initialized: false,
    }));
    if share {
        let key = format!("{:x}", Sha256::digest(project));
        shared(&path.with_extension(format!("{key}.session")), session).await
    } else {
        serve(tokio::io::stdin(), tokio::io::stdout(), session).await
    }
}

pub async fn run(args: &[String]) -> ExitCode {
    if start(args).await.is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

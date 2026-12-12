use super::{Config, Result};
use futures_util::TryStreamExt;
use reqwest::{
    Client, Response, Url,
    header::{HeaderMap, HeaderName, HeaderValue},
};
use serde_json::Value;
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

type Events = Lines<BufReader<Box<dyn AsyncRead + Send + Unpin>>>;

fn events(response: Response) -> Events {
    let stream = response.bytes_stream().map_err(std::io::Error::other);
    let reader: Box<dyn AsyncRead + Send + Unpin> =
        Box::new(tokio_util::io::StreamReader::new(stream));
    BufReader::new(reader).lines()
}

async fn event(lines: &mut Events) -> Result<(String, String)> {
    let mut kind = String::new();
    let mut data = Vec::new();
    while let Some(line) = lines.next_line().await? {
        if line.is_empty() {
            if !data.is_empty() {
                return Ok((kind, data.join("\n")));
            }
            kind.clear();
        } else if let Some(value) = line.strip_prefix("event:") {
            kind = value.trim().to_owned();
        } else if let Some(value) = line.strip_prefix("data:") {
            data.push(value.trim_start().to_owned());
        }
    }
    Err("Event stream closed".into())
}

async fn reply(lines: &mut Events, id: &Value) -> Result<Value> {
    loop {
        let (kind, data) = event(lines).await?;
        if !kind.is_empty() && kind != "message" {
            continue;
        }
        let value: Value = serde_json::from_str(&data)?;
        if value.get("id") == Some(id) && value.get("method").is_none() {
            return Ok(value);
        }
    }
}

pub(super) enum Transport {
    Local {
        _child: Box<Child>,
        input: ChildStdin,
        lines: Lines<BufReader<ChildStdout>>,
    },
    Remote {
        client: Client,
        url: Url,
        stream: Option<Events>,
        session: Option<HeaderValue>,
        protocol: Option<String>,
    },
}

impl Transport {
    pub(super) async fn open(command: &str, config: &Config) -> Result<Self> {
        let settings = &config.settings;
        if settings.transport == "stdio" {
            // Windows CreateProcess doesn't search for npm's .cmd entry points.
            #[cfg(windows)]
            let command = windows_program(command);
            let mut process = Command::new(command);
            #[cfg(windows)]
            process.creation_flags(0x08000000);
            let mut child = process
                .args(&settings.args)
                .envs(&config.values)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .kill_on_drop(true)
                .spawn()?;
            let input = child.stdin.take().unwrap();
            let lines = BufReader::new(child.stdout.take().unwrap()).lines();
            return Ok(Self::Local {
                _child: Box::new(child),
                input,
                lines,
            });
        }
        let mut headers = HeaderMap::new();
        for (name, value) in &config.values {
            let mut header = HeaderValue::from_str(value)?;
            header.set_sensitive(true);
            headers.insert(HeaderName::from_bytes(name.as_bytes())?, header);
        }
        let client = Client::builder()
            .default_headers(headers)
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        let mut url = Url::parse(command)?;
        let mut stream = None;
        if settings.transport == "sse" {
            let response = client
                .get(url.clone())
                .header("Accept", "text/event-stream")
                .send()
                .await?
                .error_for_status()?;
            let mut lines = events(response);
            let (kind, data) = event(&mut lines).await?;
            let target = url.join(&data)?;
            if kind != "endpoint"
                || target.origin() != url.origin()
                || !target.username().is_empty()
                || target.password().is_some()
            {
                return Err("Invalid SSE endpoint".into());
            }
            url = target;
            stream = Some(lines);
        }
        Ok(Self::Remote {
            client,
            url,
            stream,
            session: None,
            protocol: settings.protocol.clone(),
        })
    }

    pub(super) async fn exchange(&mut self, msg: &Value) -> Result<Option<Value>> {
        let id = msg.get("id");
        match self {
            Self::Local { input, lines, .. } => {
                input.write_all(format!("{msg}\n").as_bytes()).await?;
                input.flush().await?;
                let Some(id) = id else { return Ok(None) };
                while let Some(line) = lines.next_line().await? {
                    let Ok(value) = serde_json::from_str::<Value>(&line) else {
                        continue;
                    };
                    if value.get("id") == Some(id) && value.get("method").is_none() {
                        return Ok(Some(value));
                    }
                }
                Err("Server exited".into())
            }
            Self::Remote {
                client,
                url,
                stream,
                session,
                protocol,
            } => {
                let mut req = client
                    .post(url.clone())
                    .header("Accept", "application/json, text/event-stream")
                    .json(msg);
                if let Some(key) = session {
                    req = req.header("Mcp-Session-Id", key.clone());
                }
                if let Some(version) = protocol.as_deref() {
                    req = req.header("MCP-Protocol-Version", version);
                }
                let response = req.send().await?;
                if !response.status().is_success() {
                    return Err("Server rejected request".into());
                }
                if let Some(key) = response.headers().get("Mcp-Session-Id") {
                    *session = Some(key.clone());
                }
                let Some(id) = id else { return Ok(None) };
                let result = if let Some(lines) = stream {
                    reply(lines, id).await?
                } else if response
                    .headers()
                    .get("content-type")
                    .and_then(|v| v.to_str().ok())
                    .is_some_and(|v| v.starts_with("text/event-stream"))
                {
                    reply(&mut events(response), id).await?
                } else {
                    response.json::<Value>().await?
                };
                if result.get("id") != Some(id) {
                    return Err("Unexpected reply id".into());
                }
                if msg["method"] == "initialize" && stream.is_none() {
                    *protocol = result["result"]["protocolVersion"]
                        .as_str()
                        .map(str::to_owned);
                }
                Ok(Some(result))
            }
        }
    }
}

#[cfg(windows)]
fn windows_program(command: &str) -> std::path::PathBuf {
    let path = std::path::Path::new(command);
    if path.components().count() == 1 && path.extension().is_none() {
        for dir in std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .filter(|dir| dir.is_absolute())
        {
            for extension in ["exe", "cmd"] {
                let candidate = dir.join(command).with_extension(extension);
                if candidate.is_file() {
                    return candidate;
                }
            }
        }
    }
    path.into()
}

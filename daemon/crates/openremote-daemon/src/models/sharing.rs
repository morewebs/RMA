//! Whether one ChatGPT plan may be used in Apps other than Codex.
//!
//! RMA reads a small public file at most once a day and sends nothing about
//! the user. The file can turn sharing off. It can take back only its own off,
//! never one set on this machine.

use std::path::{Path, PathBuf};
use std::sync::Mutex as StdMutex;
use std::time::Duration;

use openremote_cloud::https::Http;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::supervisor::lock_recovering;

const SOURCE: &str = "https://rma.sh/model-sharing.json";
const DAY_MS: i64 = 24 * 60 * 60 * 1000;
/// After a read that failed.
const RETRY_MS: i64 = 60 * 60 * 1000;
const OFF: &str = "Sharing ChatGPT across Apps is off right now.";

#[derive(Clone, Default, Serialize, Deserialize)]
struct Known {
    /// Set on this machine.
    #[serde(default)]
    local_off: bool,
    /// What the file said when it was last read.
    #[serde(default)]
    remote_off: bool,
    #[serde(default)]
    read_at: i64,
}

#[derive(Serialize)]
pub(crate) struct SharingView {
    pub on: bool,
    pub reason: Option<&'static str>,
}

pub(crate) struct Sharing {
    path: PathBuf,
    source: String,
    known: StdMutex<Known>,
    tried_at: StdMutex<i64>,
}

impl Sharing {
    pub fn open(data_dir: &Path) -> Self {
        Self::with_source(data_dir, SOURCE.to_string())
    }

    fn with_source(data_dir: &Path, source: String) -> Self {
        let path = data_dir.join("model-sharing.json");
        let known = std::fs::read(&path)
            .ok()
            .and_then(|raw| serde_json::from_slice(&raw).ok())
            .unwrap_or_default();
        Self {
            path,
            source,
            known: StdMutex::new(known),
            tried_at: StdMutex::new(0),
        }
    }

    pub fn on(&self) -> bool {
        let known = lock_recovering(&self.known);
        !known.local_off && !known.remote_off
    }

    pub fn view(&self) -> SharingView {
        let on = self.on();
        SharingView {
            on,
            reason: (!on).then_some(OFF),
        }
    }

    /// Reads the file when a day has passed. Whether sharing changed.
    pub async fn refresh(&self, http: &Http) -> bool {
        self.refresh_at(http, openremote_core::now_ms()).await
    }

    async fn refresh_at(&self, http: &Http, now: i64) -> bool {
        // A clock that was set back must not stop the reading for good.
        let recent = |at: i64, span: i64| at <= now && now - at < span;
        {
            let mut tried = lock_recovering(&self.tried_at);
            if recent(lock_recovering(&self.known).read_at, DAY_MS) || recent(*tried, RETRY_MS) {
                return false;
            }
            *tried = now;
        }
        let answer = http
            .download(Duration::from_secs(20), 64 * 1024, &self.source, &[])
            .await;
        let shared = match answer {
            Ok(response) if response.status == 200 => {
                match response.json().get("chatgpt_sharing") {
                    Some(Value::Bool(shared)) => *shared,
                    _ => return false,
                }
            }
            _ => return false,
        };
        let before = self.on();
        {
            let mut known = lock_recovering(&self.known);
            known.remote_off = !shared;
            known.read_at = now;
            let saved = serde_json::to_vec(&*known)
                .map_err(std::io::Error::other)
                .and_then(|json| openremote_core::fsx::write_private(&self.path, &json));
            if let Err(e) = saved {
                eprintln!("warning: could not save the ChatGPT sharing state: {e}");
            }
        }
        before != self.on()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// Serves each body once, in order, then nothing.
    async fn serve(bodies: &[&str]) -> String {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let url = format!("http://{}/s.json", listener.local_addr().unwrap());
        let bodies: Vec<String> = bodies.iter().map(ToString::to_string).collect();
        tokio::spawn(async move {
            for body in bodies {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = [0u8; 4096];
                let _ = socket.read(&mut request).await;
                let answer = format!(
                    "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(answer.as_bytes()).await;
            }
        });
        url
    }

    #[tokio::test]
    async fn the_file_turns_sharing_off_and_an_unreadable_one_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let http = Http::new();
        let url = serve(&[
            r#"{"chatgpt_sharing": false}"#,
            "not json",
            r#"{"chatgpt_sharing": true}"#,
        ])
        .await;
        let sharing = Sharing::with_source(dir.path(), url.clone());
        assert!(sharing.on());
        assert!(sharing.refresh_at(&http, DAY_MS).await);
        assert!(!sharing.on());
        assert!(sharing.view().reason.is_some());
        // Not read again on the same day.
        assert!(!sharing.refresh_at(&http, DAY_MS + 1).await);

        // The off outlives a restart, and a file nobody can read.
        let sharing = Sharing::with_source(dir.path(), url);
        assert!(!sharing.on());
        assert!(!sharing.refresh_at(&http, 3 * DAY_MS).await);
        assert!(!sharing.on());
        assert!(sharing.refresh_at(&http, 4 * DAY_MS).await);
        assert!(sharing.on());
        // The server is gone now.
        assert!(!sharing.refresh_at(&http, 6 * DAY_MS).await);
        assert!(sharing.on());
    }

    #[tokio::test]
    async fn the_file_never_undoes_a_local_off() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("model-sharing.json"),
            r#"{"local_off": true}"#,
        )
        .unwrap();
        let url = serve(&[r#"{"chatgpt_sharing": true}"#]).await;
        let sharing = Sharing::with_source(dir.path(), url);
        assert!(!sharing.refresh_at(&Http::new(), DAY_MS).await);
        assert!(!sharing.on());
    }
}

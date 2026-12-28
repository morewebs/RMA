//! The one line `opencode serve` prints when it is ready.
//!
//! v1 prints `opencode server listening on http://127.0.0.1:<port>`.
//! v2 dropped the product name: `server listening on http://127.0.0.1:<port>`.
//! The v1 prefix is tried first: a line that names the product is a v1
//! server's.

use std::time::Duration;

use openremote_harness::startup::until_ready;
use openremote_harness::{DriverError, LineReader};
use tokio::io::BufReader;
use tokio::process::{Child, ChildStderr, ChildStdout, Command};
use tokio::time::Instant;

/// How long OpenCode may print nothing before it listens.
pub(crate) const START_TIMEOUT: Duration = Duration::from_secs(30);
/// The same for a server that only answers a question: shorter than the time
/// its caller waits, so that the reason is still told.
pub(crate) const ASK_TIMEOUT: Duration = Duration::from_secs(25);

/// Which serve generation produced the listening line. The HTTP bodies
/// diverged with it (v2 prompts are `{text}`, not `{prompt:{text}}`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Wire {
    V1,
    V2,
}

impl Wire {
    /// Route prefix for this serve generation: v1 exposes `/session`, `/event`,
    /// `/command`; v2 prefixes the HTTP surface with `/api`.
    pub(crate) fn prefix(self) -> &'static str {
        match self {
            Wire::V1 => "",
            Wire::V2 => "/api",
        }
    }

    pub(crate) fn path(self, suffix: &str) -> String {
        format!("{}{}", self.prefix(), suffix)
    }
}

/// A server that ends within this time gets a second try.
const QUICK: Duration = Duration::from_secs(10);
/// The wait before that try.
const PAUSE: Duration = Duration::from_millis(500);

/// A server that listens, with the rest of its output. Dropping `child` stops
/// it, where the command says so.
pub(crate) struct Server {
    pub child: Child,
    pub stdout: LineReader<BufReader<ChildStdout>>,
    pub stderr: ChildStderr,
    pub wire: Wire,
    pub port: u16,
}

/// Starts the server and waits until it listens. One that ends at once is
/// started again, once: OpenCode sets up its database on first use and after
/// an update, and of two that do so at the same moment one gives up.
pub(crate) async fn serve(command: &mut Command, silence: Duration) -> Result<Server, DriverError> {
    let began = Instant::now();
    match start(command, silence).await {
        Err(DriverError::Start(_)) if began.elapsed() < QUICK => {
            tokio::time::sleep(PAUSE).await;
            start(command, silence).await
        }
        answer => answer,
    }
}

async fn start(command: &mut Command, silence: Duration) -> Result<Server, DriverError> {
    let mut child = command
        .spawn()
        .map_err(|e| DriverError::Spawn(format!("opencode: {e}")))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| DriverError::Spawn("stdout not piped".into()))?;
    let mut stderr = child
        .stderr
        .take()
        .ok_or_else(|| DriverError::Spawn("stderr not piped".into()))?;
    let ((wire, port), stdout) = listening(&mut child, stdout, &mut stderr, silence).await?;
    Ok(Server {
        child,
        stdout,
        stderr,
        wire,
        port,
    })
}

/// Where the server listens, once it says so, and the rest of its stdout.
async fn listening(
    child: &mut Child,
    stdout: ChildStdout,
    stderr: &mut ChildStderr,
    silence: Duration,
) -> Result<((Wire, u16), LineReader<BufReader<ChildStdout>>), DriverError> {
    until_ready(
        "OpenCode",
        child,
        stdout,
        stderr,
        silence,
        parse_listen_line,
    )
    .await
}

pub(crate) fn parse_listen_line(line: &str) -> Option<(Wire, u16)> {
    let line = line.trim();
    // The v1 prefix first: it ends with the v2 one, so a test that only
    // looked for the shorter prefix could not tell a v1 line from a v2 one,
    // and reading a v1 server as Wire::V2 sends it v2 bodies. The port is no
    // clue either way: both lines leave the same `127.0.0.1:<port>` tail and
    // the last segment is read from it.
    let (wire, rest) = if let Some(rest) = line.strip_prefix("opencode server listening on ") {
        (Wire::V1, rest)
    } else {
        (Wire::V2, line.strip_prefix("server listening on ")?)
    };
    let port = rest.rsplit(':').next()?.trim().parse().ok()?;
    Some((wire, port))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v1_and_v2_listen_lines() {
        assert_eq!(
            parse_listen_line("opencode server listening on http://127.0.0.1:4096\r"),
            Some((Wire::V1, 4096))
        );
        assert_eq!(
            parse_listen_line("server listening on http://127.0.0.1:58914"),
            Some((Wire::V2, 58914))
        );
        assert!(parse_listen_line("Database is not empty and has no session table").is_none());
    }

    /// The first start loses the race for a new database, the second finds it
    /// ready.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_server_that_ends_at_once_is_started_once_more() {
        let folder = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir(&folder).unwrap();
        let script = "echo x >> tries; [ $(wc -l < tries) -ge $NEEDED ] || exit 1; \
                      echo 'server listening on http://127.0.0.1:58914'; exec sleep 30";
        let command = |needed: &str| {
            let mut command = Command::new("/bin/sh");
            command
                .args(["-c", script])
                .env("NEEDED", needed)
                .current_dir(&folder)
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .kill_on_drop(true);
            command
        };
        let tries = || std::fs::read_to_string(folder.join("tries")).unwrap();
        let server = serve(&mut command("2"), START_TIMEOUT).await.unwrap();
        assert_eq!((server.wire, server.port), (Wire::V2, 58914));
        assert_eq!(tries().lines().count(), 2);

        // Twice is the most: what is really broken is told.
        let failed = serve(&mut command("9"), START_TIMEOUT).await;
        assert!(matches!(failed, Err(DriverError::Start(_))));
        assert_eq!(tries().lines().count(), 4);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}

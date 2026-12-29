//! Running the user's own ssh, with their config, their keys and their agent,
//! so that a host answers here as it does in their terminal. Nothing may ask a
//! question: what would be one is a failure with a reason. RMA never opens a
//! key; ssh does.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};

const KEEP_BYTES: usize = 256 * 1024;

/// ssh's own exit code when it, and not the command, failed.
pub(super) const NOT_CONNECTED: i32 = 255;

/// Where to connect, checked so that it is an address and can say nothing
/// else on a command line, also when the user's config hands it to a proxy
/// command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Target {
    destination: String,
    port: Option<u16>,
}

impl Target {
    /// A name from the config, `user@host`, `user@host:port` or
    /// `ssh://user@host:port`.
    pub fn read(said: &str) -> Option<Self> {
        let said = said.strip_prefix("ssh://").unwrap_or(said);
        let said = said.strip_suffix('/').unwrap_or(said);
        let (user, host) = match said.rsplit_once('@') {
            Some((user, host)) => (Some(user), host),
            None => (None, said),
        };
        let word = |value: &str, more: &str| {
            value.len() <= 253
                && value.starts_with(|c: char| c.is_alphanumeric() || c == '_')
                && value
                    .chars()
                    .all(|c| c.is_alphanumeric() || more.contains(c))
        };
        // A Windows account may be `domain\user`, or an email address.
        if user.is_some_and(|user| !word(user, "._-+@\\")) {
            return None;
        }
        let number = |port: &str| port.parse::<u16>().ok().filter(|port| *port > 0);
        let (host, port) = if let Some(rest) = host.strip_prefix('[') {
            let (host, port) = rest.split_once(']')?;
            let port = match port.strip_prefix(':') {
                Some(port) => Some(number(port)?),
                None if port.is_empty() => None,
                None => return None,
            };
            let plain = host.split('%').next().unwrap_or(host);
            plain.parse::<std::net::Ipv6Addr>().ok()?;
            (host, port)
        } else if host.matches(':').count() == 1 {
            let (host, port) = host.split_once(':')?;
            (host, Some(number(port)?))
        } else {
            (host, None)
        };
        let v6 = host.contains(':');
        if !(word(host, "._-")
            || v6
                && host
                    .chars()
                    .all(|c| c.is_alphanumeric() || ":.%".contains(c)))
        {
            return None;
        }
        Some(Self {
            destination: match user {
                Some(user) => format!("{user}@{host}"),
                None => host.to_string(),
            },
            port,
        })
    }
}

/// The system's ssh, looked for in fixed places only.
pub(super) fn program() -> Option<PathBuf> {
    let candidates: Vec<PathBuf> = if cfg!(windows) {
        let folder = |variable: &str, usual: &str| {
            std::env::var_os(variable).map_or_else(|| PathBuf::from(usual), PathBuf::from)
        };
        let programs = folder("ProgramFiles", r"C:\Program Files");
        vec![
            folder("SystemRoot", r"C:\Windows").join(r"System32\OpenSSH\ssh.exe"),
            programs.join(r"OpenSSH\ssh.exe"),
            programs.join(r"Git\usr\bin\ssh.exe"),
        ]
    } else {
        ["/usr/bin", "/usr/local/bin", "/opt/homebrew/bin", "/bin"]
            .iter()
            .map(|folder| Path::new(folder).join("ssh"))
            .collect()
    };
    candidates.into_iter().find(|path| path.is_file())
}

/// A folder of this run's own, gone with it.
pub(super) struct Scratch(PathBuf);

impl Scratch {
    pub fn new() -> std::io::Result<Self> {
        let dir = std::env::temp_dir().join(format!("rma-setup-{}", uuid::Uuid::new_v4()));
        #[cfg_attr(windows, allow(unused_mut))]
        let mut folder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut folder, 0o700);
        folder.create(&dir)?;
        Ok(Self(dir))
    }

    pub fn known_hosts(&self) -> PathBuf {
        self.0.join("known_hosts")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(super) enum Keys<'a> {
    /// The host's key must be known. `confirmed` holds one that the user said
    /// yes to, for a config whose own known hosts are kept elsewhere.
    Known { confirmed: Option<&'a Path> },
    /// One look at the host's key, written to this file and nowhere else,
    /// without signing in.
    Look { into: &'a Path },
}

fn args(target: &Target, keys: &Keys, command: &str) -> Vec<String> {
    let mut args = vec!["-T".to_string()];
    let mut option = |said: &str| args.extend(["-o".to_string(), said.to_string()]);
    for said in [
        "BatchMode=yes",
        "ConnectTimeout=15",
        "ServerAliveInterval=15",
        "ServerAliveCountMax=4",
        "RemoteCommand=none",
        "RequestTTY=no",
        "PermitLocalCommand=no",
        "ForwardAgent=no",
        "ForwardX11=no",
        "ClearAllForwardings=yes",
        // A connection that is open already may be used, but one that this
        // opened must not outlive it.
        "ControlMaster=no",
        // What went wrong is read from what ssh says.
        "LogLevel=INFO",
    ] {
        option(said);
    }
    let file = |path: &Path| {
        let path = path.to_string_lossy().replace('\\', "/");
        format!("\"{}\"", path.replace('%', "%%"))
    };
    match keys {
        Keys::Known { confirmed } => {
            option("StrictHostKeyChecking=yes");
            if let Some(confirmed) = confirmed {
                option(&format!(
                    "UserKnownHostsFile={} ~/.ssh/known_hosts",
                    file(confirmed)
                ));
            }
        }
        Keys::Look { into } => {
            option("StrictHostKeyChecking=accept-new");
            option(&format!("UserKnownHostsFile={}", file(into)));
            for said in [
                "HashKnownHosts=no",
                "UpdateHostKeys=no",
                "PreferredAuthentications=none",
                "PubkeyAuthentication=no",
                "IdentityAgent=none",
                "ControlPath=none",
            ] {
                option(said);
            }
        }
    }
    if let Some(port) = target.port {
        args.extend(["-p".to_string(), port.to_string()]);
    }
    args.extend([
        "--".to_string(),
        target.destination.clone(),
        command.to_string(),
    ]);
    args
}

#[derive(Debug, Default)]
pub(super) struct Outcome {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

async fn drain(from: Option<impl AsyncRead + Unpin>) -> String {
    let mut kept: Vec<u8> = Vec::new();
    let Some(mut from) = from else {
        return String::new();
    };
    let mut buffer = [0u8; 8 * 1024];
    while let Ok(n @ 1..) = from.read(&mut buffer).await {
        kept.extend_from_slice(&buffer[..n]);
        if kept.len() > 2 * KEEP_BYTES {
            kept.drain(..kept.len() - KEEP_BYTES);
        }
    }
    String::from_utf8_lossy(&kept).into_owned()
}

/// Runs one command on the host, with `input` as what it reads. Dropping this
/// stops ssh. None: it took longer than `limit`.
pub(super) async fn run(
    program: &Path,
    target: &Target,
    keys: Keys<'_>,
    command: &str,
    input: &str,
    limit: Duration,
) -> std::io::Result<Option<Outcome>> {
    let mut ssh = tokio::process::Command::new(program);
    ssh.args(args(target, &keys, command))
        .env("LC_ALL", "C")
        // No window may ask for a password in ssh's place.
        .env("SSH_ASKPASS_REQUIRE", "never")
        .env_remove("SSH_ASKPASS")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    ssh.creation_flags(openremote_harness::creation_flags());
    let mut child = ssh.spawn()?;
    let (mut stdin, stdout, stderr) =
        (child.stdin.take(), child.stdout.take(), child.stderr.take());
    let work = async {
        let write = async {
            if let Some(mut stdin) = stdin.take() {
                // A host that hangs up early closes this; its answer says why.
                let _ = stdin.write_all(input.as_bytes()).await;
                let _ = stdin.shutdown().await;
            }
        };
        let (_, stdout, stderr, status) =
            tokio::join!(write, drain(stdout), drain(stderr), child.wait());
        Ok(Outcome {
            code: status?.code(),
            stdout,
            stderr,
        })
    };
    match tokio::time::timeout(limit, work).await {
        Ok(outcome) => outcome.map(Some),
        Err(_) => Ok(None),
    }
}

/// Why ssh did not get through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Trouble {
    UnknownKey,
    KeyChanged,
    /// It takes keys, and none of the user's.
    Refused,
    /// It would take a password.
    Password,
    Unreachable,
    Other,
}

pub(super) fn trouble(stderr: &str) -> Trouble {
    let said = stderr.to_ascii_lowercase();
    let has = |needles: &[&str]| needles.iter().any(|needle| said.contains(needle));
    if has(&[
        "remote host identification has changed",
        "host key mismatch",
        "revoked host key",
    ]) || said.contains("host key for") && said.contains("has changed")
    {
        return Trouble::KeyChanged;
    }
    if has(&["host key verification failed", "host key is known for"]) {
        return Trouble::UnknownKey;
    }
    if has(&["permission denied", "too many authentication failures"]) {
        // The last such line lists what the host would take.
        let takes = said
            .lines()
            .rfind(|line| line.contains("permission denied"))
            .unwrap_or("");
        return if takes.contains("password") || takes.contains("keyboard-interactive") {
            Trouble::Password
        } else {
            Trouble::Refused
        };
    }
    if has(&[
        "timed out",
        "connection refused",
        "could not resolve hostname",
        "no route to host",
        "network is unreachable",
        "connection reset",
        "connection closed",
        "host is down",
        "kex_exchange_identification",
        "banner exchange",
    ]) {
        return Trouble::Unreachable;
    }
    Trouble::Other
}

/// The last line that says something, for a failure RMA has no words for.
pub(super) fn last_words(said: &str) -> Option<String> {
    let line = said.lines().map(str::trim).rfind(|line| !line.is_empty())?;
    let line = line.strip_prefix("rma: ").unwrap_or(line);
    Some(line.chars().filter(|c| !c.is_control()).take(300).collect())
}

/// A host's key, as ssh wrote it down.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct HostKey {
    pub line: String,
    /// `ed25519`, `ecdsa` or `rsa`, as the host's own key file is called.
    pub kind: String,
    /// What `ssh-keygen -l` shows for it.
    pub fingerprint: String,
}

impl HostKey {
    pub fn read(known_hosts: &str) -> Option<Self> {
        known_hosts.lines().find_map(|line| {
            let line = line.trim();
            let mut parts = line.split_whitespace();
            let (_, kind, key) = (parts.next()?, parts.next()?, parts.next()?);
            let key = STANDARD.decode(key).ok()?;
            let kind = match kind {
                "ssh-rsa" => "rsa",
                kind if kind.starts_with("ecdsa-") => "ecdsa",
                kind => kind.strip_prefix("ssh-")?,
            };
            Some(Self {
                line: line.to_string(),
                kind: kind.to_string(),
                fingerprint: format!("SHA256:{}", STANDARD_NO_PAD.encode(Sha256::digest(key))),
            })
        })
    }
}

#[cfg(test)]
pub(super) fn args_for_test(target: &Target, keys: &Keys) -> Vec<String> {
    args(target, keys, "true")
}

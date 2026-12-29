//! The environment commands run in: the user's own, as in their terminal.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};

/// Set so that no command waits for an answer nobody can give.
const QUIET: [(&str, &str); 4] = [
    ("GIT_TERMINAL_PROMPT", "0"),
    ("GIT_PAGER", "cat"),
    ("PAGER", "cat"),
    ("GIT_EDITOR", "true"),
];

pub(super) type Vars = BTreeMap<OsString, OsString>;

/// The whole environment for one command.
pub(super) async fn for_command() -> Vars {
    let mut vars: Vars = std::env::vars_os().collect();
    platform::add_user(&mut vars).await;
    finish(vars)
}

/// The PATH of the user's own terminal. `None` while their shell has not
/// answered yet.
pub async fn user_path() -> Option<OsString> {
    #[cfg(windows)]
    return Some(platform::search_path());
    #[cfg(unix)]
    return platform::login_path().await;
}

fn finish(mut vars: Vars) -> Vars {
    vars.retain(|name, _| !is_private(name));
    for (name, value) in QUIET {
        // Windows names ignore case, and two spellings must not both exist.
        vars.retain(|have, _| !same_name(have, name));
        vars.insert(name.into(), value.into());
    }
    vars
}

fn same_name(have: &OsStr, name: &str) -> bool {
    if cfg!(windows) {
        have.eq_ignore_ascii_case(name)
    } else {
        have == name
    }
}

/// Variables that belong to the program this runs in, not to the user.
pub(crate) fn is_private(name: &OsStr) -> bool {
    let name = name.to_string_lossy().to_ascii_uppercase();
    name.starts_with("OPENREMOTE_") || name.starts_with("RMA_")
}

/// The login environment, read by a task of its own. A command waits for it
/// only a while, and a reading that is slow or fails does not count for ever.
#[cfg(any(unix, test))]
mod login {
    use std::future::Future;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use tokio::sync::watch;

    use super::Vars;
    use crate::shell::lock;

    #[derive(Clone)]
    pub enum Reading {
        /// Commands wait for it until then.
        Busy(Instant),
        Done(Arc<Vars>),
        Failed(Instant),
    }

    pub struct Login {
        reading: Mutex<Option<watch::Receiver<Reading>>>,
        /// How long commands wait for the first reading.
        wait: Duration,
        /// How long after a failure it is tried again.
        again: Duration,
    }

    impl Login {
        pub const fn new(wait: Duration, again: Duration) -> Self {
            Self {
                reading: Mutex::new(None),
                wait,
                again,
            }
        }

        /// The environment, or `None` when it is not there in time.
        pub async fn vars<F>(&self, read: impl FnOnce() -> F) -> Option<Arc<Vars>>
        where
            F: Future<Output = Option<Vars>> + Send + 'static,
        {
            let mut reading = self.current(read);
            let state = reading.borrow().clone();
            let until = match state {
                Reading::Done(vars) => return Some(vars),
                Reading::Failed(_) => return None,
                Reading::Busy(until) => until,
            };
            let left = until.saturating_duration_since(Instant::now());
            let done = reading.wait_for(|state| !matches!(state, Reading::Busy(_)));
            match tokio::time::timeout(left, done).await.ok()?.ok().as_deref() {
                Some(Reading::Done(vars)) => Some(vars.clone()),
                _ => None,
            }
        }

        /// The reading that counts now. Starts `read` when there is none.
        pub fn current<F>(&self, read: impl FnOnce() -> F) -> watch::Receiver<Reading>
        where
            F: Future<Output = Option<Vars>> + Send + 'static,
        {
            let mut current = lock(&self.reading);
            let mut wait = self.wait;
            if let Some(reading) = &*current {
                let state = reading.borrow().clone();
                match state {
                    Reading::Done(_) => return reading.clone(),
                    Reading::Failed(at) if at.elapsed() < self.again => return reading.clone(),
                    // This one is only for later commands. It would be the
                    // same wait again for a profile that never answers.
                    Reading::Failed(_) => wait = Duration::ZERO,
                    Reading::Busy(_) if reading.has_changed().is_ok() => return reading.clone(),
                    // Its runtime ended before it did.
                    Reading::Busy(_) => {}
                }
            }
            let (send, reading) = watch::channel(Reading::Busy(Instant::now() + wait));
            let read = read();
            tokio::spawn(async move {
                send.send_replace(match read.await {
                    Some(vars) => Reading::Done(Arc::new(vars)),
                    None => Reading::Failed(Instant::now()),
                });
            });
            *current = Some(reading.clone());
            reading
        }
    }
}

#[cfg(windows)]
pub(crate) use platform::search_path;
#[cfg(unix)]
pub(crate) use platform::{login_shell, prepare};

#[cfg(windows)]
mod platform {
    use std::ffi::{OsStr, OsString};
    use std::path::{Path, PathBuf};

    use super::super::registry::{self, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    use super::{Vars, same_name};

    pub async fn add_user(vars: &mut Vars) {
        let name = vars
            .keys()
            .find(|name| same_name(name, "PATH"))
            .cloned()
            .unwrap_or_else(|| "PATH".into());
        vars.insert(name, search_path());
        // A program that writes to a pipe instead of a console falls back to
        // an old code page in Python, which then fails on most characters.
        if !vars.keys().any(|name| same_name(name, "PYTHONIOENCODING")) {
            vars.insert("PYTHONIOENCODING".into(), "utf-8".into());
        }
    }

    /// This process's PATH, then what the registry has beyond it: a tool
    /// installed while this process was running is found at once.
    pub fn search_path() -> OsString {
        let machine = registry::text(
            HKEY_LOCAL_MACHINE,
            r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment",
            "Path",
        );
        let user = registry::text(HKEY_CURRENT_USER, "Environment", "Path");
        merge(
            &std::env::var_os("PATH").unwrap_or_default(),
            &[machine, user].map(Option::unwrap_or_default),
        )
    }

    pub fn merge(own: &OsStr, more: &[String]) -> OsString {
        let mut dirs: Vec<PathBuf> = Vec::new();
        let key = |dir: &Path| {
            dir.to_string_lossy()
                .replace('/', "\\")
                .trim_end_matches('\\')
                .to_lowercase()
        };
        let own = std::env::split_paths(own);
        for dir in own.chain(more.iter().flat_map(std::env::split_paths)) {
            if !dir.as_os_str().is_empty() && !dirs.iter().any(|have| key(have) == key(&dir)) {
                dirs.push(dir);
            }
        }
        std::env::join_paths(&dirs).unwrap_or_else(|_| std::env::var_os("PATH").unwrap_or_default())
    }
}

#[cfg(unix)]
mod platform {
    use std::ffi::OsString;
    use std::io::Read;
    use std::os::unix::ffi::OsStringExt;
    use std::path::PathBuf;
    use std::time::Duration;

    use tokio::process::Command;

    use super::Vars;
    use super::login::Login;
    use crate::shell::tree;

    /// How long the user's shell may take to start.
    const LIMIT: Duration = Duration::from_secs(30);
    /// How long commands wait for that.
    const WAIT: Duration = Duration::from_secs(4);
    /// When to try again after it failed.
    const AGAIN: Duration = Duration::from_secs(60);
    const MARK: &str = "__environment_starts_here__";
    const END: &str = "__environment_ends_here__";

    static LOGIN: Login = Login::new(WAIT, AGAIN);

    /// The shell the user logs in with.
    pub fn login_shell() -> PathBuf {
        let shell = std::env::var_os("SHELL").map(PathBuf::from);
        let usual = if cfg!(target_os = "macos") {
            "/bin/zsh"
        } else {
            "/bin/bash"
        };
        [shell, Some(usual.into())]
            .into_iter()
            .flatten()
            .find(|path| path.is_absolute() && path.is_file())
            .unwrap_or_else(|| "/bin/sh".into())
    }

    /// Reads the login environment ahead of the first command.
    pub fn prepare() {
        drop(LOGIN.current(read));
    }

    pub async fn login_path() -> Option<OsString> {
        let login = LOGIN.vars(read).await?;
        login.get(&OsString::from("PATH")).cloned()
    }

    pub async fn add_user(vars: &mut Vars) {
        if let Some(login) = LOGIN.vars(read).await {
            vars.extend((*login).clone());
            return;
        }
        // The profile has not answered yet: at least find the usual tools.
        let path = vars.get(&OsString::from("PATH")).cloned();
        let mut dirs: Vec<PathBuf> = path.iter().flat_map(std::env::split_paths).collect();
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let usual = ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"];
        for dir in home
            .iter()
            .flat_map(|home| [home.join(".local/bin"), home.join(".cargo/bin")])
            .chain(usual.map(PathBuf::from))
        {
            if !dirs.contains(&dir) {
                dirs.push(dir);
            }
        }
        if let Ok(path) = std::env::join_paths(&dirs) {
            vars.insert("PATH".into(), path);
        }
    }

    /// Asks the user's shell, started as a terminal would start it.
    async fn read() -> Option<Vars> {
        let mut command = Command::new(login_shell());
        command
            .args(["-l", "-i", "-c"])
            .arg(format!("printf {MARK}; env -0; printf {END}; exit"))
            .kill_on_drop(true);
        let (mut child, tree, mut output) = tree::spawn(command).ok()?;
        let reading = tokio::task::spawn_blocking(move || {
            let mut bytes = Vec::new();
            let mut buffer = [0; 8192];
            // Not to the end of the pipe: an agent the profile starts, such
            // as ssh-agent, may hold it open.
            while !ends_with_mark(&bytes) {
                match output.read(&mut buffer) {
                    Ok(count) if count > 0 => bytes.extend_from_slice(&buffer[..count]),
                    _ => break,
                }
            }
            bytes
        });
        let bytes = tokio::time::timeout(LIMIT, reading).await;
        if bytes.is_err() {
            // An interactive shell ignores a polite request.
            tree.kill();
        }
        tokio::spawn(async move { child.wait().await });
        parse(&bytes.ok()?.ok()?)
    }

    fn ends_with_mark(bytes: &[u8]) -> bool {
        let recent = bytes.len().saturating_sub(16 * 1024);
        let end = END.as_bytes();
        bytes[recent..].windows(end.len()).any(|part| part == end)
    }

    pub fn parse(bytes: &[u8]) -> Option<Vars> {
        let mark = MARK.as_bytes();
        let at = bytes.windows(mark.len()).rposition(|part| part == mark)?;
        let mut vars = Vars::new();
        for entry in bytes[at + mark.len()..].split(|byte| *byte == 0) {
            let Some(equals) = entry.iter().position(|byte| *byte == b'=') else {
                continue;
            };
            let name = OsString::from_vec(entry[..equals].to_vec());
            // These describe the shell that was asked, not the user.
            if ["_", "SHLVL", "PWD", "OLDPWD"]
                .iter()
                .any(|own| name == *own)
            {
                continue;
            }
            vars.insert(name, OsString::from_vec(entry[equals + 1..].to_vec()));
        }
        vars.contains_key(&OsString::from("PATH")).then_some(vars)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_variables_go_and_prompts_are_off() {
        let vars = [
            ("OPENREMOTE_TOKEN", "secret"),
            ("RMA_PORT", "1"),
            ("EDITOR", "vim"),
            ("PAGER", "less"),
        ]
        .map(|(name, value)| (name.into(), value.into()));
        let vars = finish(vars.into_iter().collect());
        let get = |name: &str| vars.get(OsStr::new(name)).and_then(|v| v.to_str());
        assert_eq!(get("OPENREMOTE_TOKEN"), None);
        assert_eq!(get("RMA_PORT"), None);
        assert_eq!(get("EDITOR"), Some("vim"));
        assert_eq!(get("PAGER"), Some("cat"));
        assert_eq!(get("GIT_TERMINAL_PROMPT"), Some("0"));
    }

    fn some(path: &str) -> Option<Vars> {
        Some([("PATH".into(), path.into())].into_iter().collect())
    }

    #[tokio::test]
    async fn a_slow_profile_is_used_once_it_has_answered() {
        use std::time::Duration;
        let login = login::Login::new(Duration::from_millis(50), Duration::from_secs(600));
        let (answer, slow) = tokio::sync::oneshot::channel::<()>();
        let read = || async move {
            slow.await.unwrap();
            some("/slow")
        };
        assert!(login.vars(read).await.is_none(), "did not wait for ever");
        // Later commands neither wait nor start another one.
        assert!(login.vars(|| async { some("/second") }).await.is_none());
        answer.send(()).unwrap();
        let vars = loop {
            if let Some(vars) = login.vars(|| async { some("/second") }).await {
                break vars;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        };
        assert_eq!(Some(&*vars), some("/slow").as_ref());
    }

    #[tokio::test]
    async fn a_profile_that_failed_is_asked_again_later() {
        use std::time::Duration;
        let wait = Duration::from_secs(60);
        let patient = login::Login::new(wait, Duration::from_secs(600));
        assert!(patient.vars(|| async { None }).await.is_none());
        assert!(patient.vars(|| async { some("/x") }).await.is_none());

        let eager = login::Login::new(wait, Duration::ZERO);
        assert!(eager.vars(|| async { None }).await.is_none());
        loop {
            if let Some(vars) = eager.vars(|| async { some("/x") }).await {
                assert_eq!(Some(&*vars), some("/x").as_ref());
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    #[cfg(windows)]
    #[test]
    fn folders_from_the_registry_are_added_once() {
        let merged = platform::merge(
            OsStr::new(r"C:\Windows;C:\Tools\"),
            &[r"c:\windows;C:\New".into(), r"C:/Tools;;D:\More".into()],
        );
        assert_eq!(merged, r"C:\Windows;C:\Tools\;C:\New;D:\More");
    }

    #[cfg(unix)]
    #[test]
    fn a_noisy_profile_does_not_spoil_the_environment() {
        let vars = platform::parse(
            b"Welcome!\nA=no\0__environment_starts_here__PATH=/x:/y\0NOTE=a=b\nc\0PWD=/\0",
        )
        .unwrap();
        assert_eq!(vars.get(OsStr::new("PATH")).unwrap(), "/x:/y");
        assert_eq!(vars.get(OsStr::new("NOTE")).unwrap(), "a=b\nc");
        assert!(!vars.contains_key(OsStr::new("PWD")));
        assert!(!vars.contains_key(OsStr::new("A")));
        assert_eq!(platform::parse(b"no answer"), None);
    }
}

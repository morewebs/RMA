//! Which shells a person can open here, and how one starts: as their own
//! terminal would start it, with nothing of RMA in its environment.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use portable_pty::CommandBuilder;
use serde::Serialize;

use crate::shell::env::is_private;

/// A shell of this computer, as the console names it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ShellChoice {
    pub id: &'static str,
    pub name: String,
    #[serde(skip)]
    path: PathBuf,
}

/// Left behind by what started RMA, and wrong in a shell under it.
const NOT_THEIRS: &[&str] = &[
    "TERM_PROGRAM",
    "TERM_PROGRAM_VERSION",
    "NO_COLOR",
    "NOTIFY_SOCKET",
    "INVOCATION_ID",
    "JOURNAL_STREAM",
    "LISTEN_FDS",
    "LISTEN_PID",
    "MAINPID",
    "WATCHDOG_USEC",
    "WATCHDOG_PID",
    "XPC_SERVICE_NAME",
];

/// Best first: the first is what opens when nobody chose.
#[cfg(unix)]
pub fn shells() -> Vec<ShellChoice> {
    let path = crate::shell::env::login_shell();
    let name = path
        .file_name()
        .map_or_else(|| "sh".into(), |name| name.to_string_lossy().into_owned());
    vec![ShellChoice {
        id: "login",
        name,
        path,
    }]
}

/// Best first: the first is what opens when nobody chose.
#[cfg(windows)]
pub fn shells() -> Vec<ShellChoice> {
    use crate::shell::ShellProgram;
    use crate::shell::registry::{self, HKEY_CURRENT_USER};

    let system =
        std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
    let mut found = Vec::new();
    let mut add = |id, name: &str, path: PathBuf| {
        if path.is_file() {
            found.push(ShellChoice {
                id,
                name: name.into(),
                path,
            });
        }
    };
    if let Some(shell) = ShellProgram::newer_power_shell() {
        add("pwsh", "PowerShell", shell.path);
    }
    let old = ShellProgram::windows_power_shell();
    add("powershell", "Windows PowerShell", old.path);
    add("cmd", "Command Prompt", system.join(r"System32\cmd.exe"));
    if let Some(shell) = ShellProgram::git() {
        add("git-bash", "Git Bash", shell.path);
    }
    // `wsl.exe` is there without a Linux system to open.
    let linux = registry::text(
        HKEY_CURRENT_USER,
        r"Software\Microsoft\Windows\CurrentVersion\Lxss",
        "DefaultDistribution",
    );
    if linux.is_some() {
        add("wsl", "WSL", system.join(r"System32\wsl.exe"));
    }
    found
}

pub(super) fn command(shell: &ShellChoice, folder: &Path) -> CommandBuilder {
    #[cfg(unix)]
    let mut command = {
        // With no program named, it is started as a login shell, which reads
        // the profile that sets up the person's PATH.
        let mut command = CommandBuilder::new_default_prog();
        command.env("SHELL", &shell.path);
        command
    };
    #[cfg(windows)]
    let mut command = {
        let mut command = CommandBuilder::new(&shell.path);
        match shell.id {
            "pwsh" | "powershell" => command.arg("-NoLogo"),
            "git-bash" => command.args(["--login", "-i"]),
            _ => {}
        }
        command
    };
    let theirs: Vec<OsString> = command
        .iter_full_env_as_str()
        .map(|(name, _)| OsString::from(name))
        .chain(std::env::vars_os().map(|(name, _)| name))
        .collect();
    for name in theirs {
        let known = name.to_string_lossy().to_ascii_uppercase();
        if is_private(&name) || NOT_THEIRS.contains(&known.as_str()) {
            command.env_remove(&name);
        }
    }
    #[cfg(windows)]
    command.env("PATH", crate::shell::env::search_path());
    command.env("TERM", "xterm-256color");
    command.env("COLORTERM", "truecolor");
    command.env("TERM_PROGRAM", "RMA");
    #[cfg(unix)]
    if ["LC_ALL", "LC_CTYPE", "LANG"]
        .iter()
        .all(|name| std::env::var_os(name).is_none_or(|value| value.is_empty()))
    {
        // A service starts without a language, and then nothing but English
        // letters can be typed or shown.
        let plain = if cfg!(target_os = "macos") {
            "en_US.UTF-8"
        } else {
            "C.UTF-8"
        };
        command.env("LANG", plain);
    }
    command.cwd(folder);
    command
}

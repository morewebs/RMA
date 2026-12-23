//! Which shell commands run in, and how it is started.

use std::path::{Path, PathBuf};

use tokio::process::Command;

/// The shell of this computer.
#[derive(Clone, Debug)]
pub(crate) struct ShellProgram {
    pub path: PathBuf,
    pub kind: Kind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// The user's own bash, zsh or sh.
    #[cfg(unix)]
    Posix,
    #[cfg(windows)]
    GitBash,
    /// PowerShell 7 or newer.
    #[cfg(windows)]
    Pwsh,
    /// The PowerShell that comes with Windows.
    #[cfg(windows)]
    WindowsPowerShell,
}

impl ShellProgram {
    /// The name of the tool that runs commands.
    pub fn tool(&self) -> &'static str {
        match self.kind {
            #[cfg(unix)]
            Kind::Posix => "Bash",
            #[cfg(windows)]
            Kind::GitBash => "Bash",
            #[cfg(windows)]
            Kind::Pwsh | Kind::WindowsPowerShell => "PowerShell",
        }
    }

    /// How people call this shell.
    pub fn name(&self) -> String {
        match self.kind {
            #[cfg(unix)]
            Kind::Posix => self
                .path
                .file_name()
                .map_or_else(|| "sh".into(), |name| name.to_string_lossy().into_owned()),
            #[cfg(windows)]
            Kind::GitBash => "Git Bash".into(),
            #[cfg(windows)]
            Kind::Pwsh => "PowerShell 7".into(),
            #[cfg(windows)]
            Kind::WindowsPowerShell => "Windows PowerShell 5.1".into(),
        }
    }
}

#[cfg(unix)]
mod platform {
    use super::*;

    impl ShellProgram {
        pub fn find() -> Self {
            // Commands are written for bash. Of the shells people use, zsh is
            // close enough; fish and others are not.
            let own = super::super::env::login_shell();
            let suits = own
                .file_name()
                .is_some_and(|name| name == "bash" || name == "zsh");
            let path = if suits {
                own
            } else {
                ["/bin/bash", "/usr/bin/bash", "/usr/local/bin/bash"]
                    .iter()
                    .map(PathBuf::from)
                    .find(|path| path.is_file())
                    .unwrap_or_else(|| "/bin/sh".into())
            };
            Self {
                path,
                kind: Kind::Posix,
            }
        }

        /// A process that runs `command`. `script` is a file it may use.
        pub fn command(&self, command: &str, script: &Path) -> std::io::Result<Command> {
            let mut shell = Command::new(&self.path);
            // One argument may not be longer than 128 KiB on Linux.
            if command.len() < 100_000 {
                shell.arg("-c").arg(command);
            } else {
                std::fs::write(script, command)?;
                shell.arg(script);
            }
            Ok(shell)
        }

        pub fn script_extension(&self) -> &'static str {
            "sh"
        }
    }
}

#[cfg(windows)]
mod platform {
    use std::ffi::OsStr;

    use super::super::env::search_path;
    use super::super::registry::{self, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    use super::*;

    /// Runs the file that is the first argument, as if its text had been
    /// given to `-c`: any length, and no quoting rules between here and there.
    const RUN_BASH: &str = r#"__c=$(<"$1"); shift; eval "unset __c; $__c""#;

    impl ShellProgram {
        pub fn find() -> Self {
            git_bash(&search_path(), &usual_folders()).map_or_else(Self::power_shell, |path| Self {
                path,
                kind: Kind::GitBash,
            })
        }

        pub fn power_shell() -> Self {
            let newer = std::env::split_paths(&search_path())
                .filter(|dir| dir.is_absolute())
                .map(|dir| dir.join("pwsh.exe"))
                .find(|path| path.is_file());
            if let Some(path) = newer {
                return Self {
                    path,
                    kind: Kind::Pwsh,
                };
            }
            let system = std::env::var_os("SystemRoot")
                .map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
            Self {
                path: system.join(r"System32\WindowsPowerShell\v1.0\powershell.exe"),
                kind: Kind::WindowsPowerShell,
            }
        }

        /// A process that runs `command`, which is first written to `script`.
        pub fn command(&self, command: &str, script: &Path) -> std::io::Result<Command> {
            let mut shell = Command::new(&self.path);
            if self.kind == Kind::GitBash {
                std::fs::write(script, command.replace("\r\n", "\n"))?;
                shell.arg("-c").arg(RUN_BASH).arg("bash").arg(script);
                return Ok(shell);
            }
            // The last lines pass on the exit code of the last command.
            std::fs::write(
                script,
                format!(
                    "{command}\n$__ok = $?\n\
                     if ($__ok) {{ exit 0 }}\n\
                     if ($LASTEXITCODE) {{ exit $LASTEXITCODE }}\n\
                     exit 1\n"
                ),
            )?;
            let file = script.to_string_lossy().replace('\'', "''");
            shell
                .args(["-NoLogo", "-NoProfile", "-NonInteractive"])
                .args(["-ExecutionPolicy", "Bypass", "-Command"])
                .arg(format!(
                    "try {{ $OutputEncoding = [Console]::OutputEncoding = \
                     New-Object System.Text.UTF8Encoding $false }} catch {{ }}; \
                     $ProgressPreference = 'SilentlyContinue'; \
                     . ([scriptblock]::Create([IO.File]::ReadAllText('{file}')))"
                ));
            Ok(shell)
        }

        pub fn script_extension(&self) -> &'static str {
            if self.kind == Kind::GitBash {
                "sh"
            } else {
                "ps1"
            }
        }
    }

    /// Where Git for Windows is when it is not on PATH.
    fn usual_folders() -> Vec<PathBuf> {
        let mut folders: Vec<PathBuf> = [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER]
            .into_iter()
            .filter_map(|root| registry::text(root, r"SOFTWARE\GitForWindows", "InstallPath"))
            .map(PathBuf::from)
            .collect();
        for (name, below) in [
            ("ProgramFiles", "Git"),
            ("ProgramW6432", "Git"),
            ("ProgramFiles(x86)", "Git"),
            ("LOCALAPPDATA", r"Programs\Git"),
            ("USERPROFILE", r"scoop\apps\git\current"),
        ] {
            if let Some(base) = std::env::var_os(name) {
                folders.push(PathBuf::from(base).join(below));
            }
        }
        folders
    }

    /// The bash that belongs to Git. A `bash.exe` on PATH is not looked at:
    /// it is often the one that starts a Linux system.
    pub fn git_bash(path: &OsStr, usual: &[PathBuf]) -> Option<PathBuf> {
        let from_git = std::env::split_paths(path)
            .filter(|dir| dir.is_absolute() && dir.join("git.exe").is_file())
            .flat_map(|dir| {
                dir.ancestors()
                    .skip(1)
                    .take(2)
                    .map(Path::to_path_buf)
                    .collect::<Vec<_>>()
            });
        from_git
            .chain(usual.iter().cloned())
            .map(|root| root.join(r"bin\bash.exe"))
            .find(|bash| bash.is_file())
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::platform::git_bash;
    use super::*;

    fn touch(path: PathBuf) -> PathBuf {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "").unwrap();
        path
    }

    #[test]
    fn bash_is_the_one_next_to_git() {
        let dir = tempfile::tempdir().unwrap();
        let wsl = touch(dir.path().join(r"System32\bash.exe"));
        let path = |dirs: &[&Path]| std::env::join_paths(dirs).unwrap();
        let system = wsl.parent().unwrap();
        assert_eq!(git_bash(&path(&[system]), &[]), None);

        let root = dir.path().join("Git");
        let bash = touch(root.join(r"bin\bash.exe"));
        for place in [r"cmd\git.exe", r"mingw64\bin\git.exe"] {
            let git = touch(root.join(place));
            let found = git_bash(&path(&[system, git.parent().unwrap()]), &[]);
            assert_eq!(found.as_ref(), Some(&bash), "{place}");
        }
        assert_eq!(git_bash(&path(&[system]), &[root]), Some(bash));
    }
}

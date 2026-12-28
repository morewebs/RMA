//! An App's own program, run for one added account: to sign in, to ask who
//! is signed in, and to sign out.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use openremote_harness::paths::app_command;
use openremote_harness::{AccountLaunch, Resolution, kill_tree};
use tokio::io::{AsyncRead, AsyncReadExt as _};
use tokio::process::Command;

use crate::freehand::FreehandTarget;
use crate::registry::Backend;

/// The most an answer is read of. The rest is drained and dropped.
const MAX_ANSWER: u64 = 256 * 1024;

#[derive(Clone)]
pub(crate) enum Program {
    Cli(Resolution),
    /// On this system, or inside WSL.
    Freehand(FreehandTarget),
    /// An ACP App, with the variables its entry sets. The entry's arguments
    /// start its chat server, so they are left out.
    Acp {
        resolution: Resolution,
        env: BTreeMap<String, String>,
    },
    /// A plugin's driver, started in the plugin's folder like for a chat.
    Plugin {
        driver: PathBuf,
        args: Vec<String>,
        dir: PathBuf,
    },
}

/// What a command said. It may name the person, so it is never logged.
pub(crate) struct Answer {
    pub ok: bool,
    pub stdout: String,
}

impl Program {
    pub fn of(backend: &Backend) -> Self {
        match backend {
            Backend::Claude(found)
            | Backend::Codex(found)
            | Backend::Grok(found)
            | Backend::Pi(found)
            | Backend::Opencode(found)
            | Backend::Agy(found)
            | Backend::Muse(found) => Self::Cli(found.clone()),
            Backend::Freehand(target) => Self::Freehand(target.clone()),
            Backend::Acp(app) => Self::Acp {
                resolution: app.resolution.clone(),
                env: app.config.env.clone(),
            },
            Backend::Plugin(plugin) => Self::Plugin {
                driver: plugin.spec.driver.clone(),
                args: plugin.spec.args.clone(),
                dir: plugin.spec.dir.clone(),
            },
        }
    }

    /// `args` on the account and on nothing else, never started in a project:
    /// its settings could name another credential.
    pub fn command(&self, launch: &AccountLaunch, args: &[String]) -> Result<Command, String> {
        let mut command = match self {
            Self::Freehand(target) => target
                .account_command(launch, args)
                .map_err(|error| error.to_string())?,
            Self::Cli(resolution) | Self::Acp { resolution, .. } => {
                let mut command = match resolution {
                    Resolution::Executable(path) => app_command(path),
                    Resolution::NodeScript { node, script } => {
                        let mut command = app_command(node);
                        command.arg(script);
                        command
                    }
                    Resolution::Unavailable => {
                        return Err("The App is not installed on this machine.".into());
                    }
                };
                if let Self::Acp { env, .. } = self {
                    command.envs(env);
                }
                command.args(&launch.args).args(args);
                launch.apply(&mut command);
                command
            }
            Self::Plugin {
                driver,
                args: own,
                dir,
            } => {
                let mut command = app_command(driver);
                command.args(own).args(&launch.args).args(args);
                command.current_dir(dir);
                launch.apply(&mut command);
                command
            }
        };
        if launch.home.is_dir() && !matches!(self, Self::Plugin { .. }) {
            command.current_dir(&launch.home);
        }
        #[cfg(windows)]
        command.creation_flags(openremote_harness::creation_flags());
        command.kill_on_drop(true);
        Ok(command)
    }

    /// Runs `args` on the account to the end, or ends it at `limit`. An error
    /// means there was no answer, never what the answer was.
    pub async fn run(
        &self,
        launch: &AccountLaunch,
        args: &[&str],
        limit: Duration,
    ) -> Result<Answer, String> {
        let args = args.iter().map(ToString::to_string).collect::<Vec<_>>();
        let mut child = self
            .command(launch, &args)?
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|_| "The App could not be started.")?;
        let stdout = child.stdout.take().expect("stdout piped");
        let stderr = child.stderr.take().expect("stderr piped");
        let finished = tokio::time::timeout(limit, async {
            tokio::join!(child.wait(), read(stdout), read(stderr))
        })
        .await;
        let Ok((status, stdout, _)) = finished else {
            kill_tree(&mut child).await;
            return Err("The App took too long to answer.".into());
        };
        Ok(Answer {
            ok: status.is_ok_and(|status| status.success()),
            stdout,
        })
    }
}

async fn read(mut pipe: impl AsyncRead + Unpin) -> String {
    let mut bytes = Vec::new();
    let _ = (&mut pipe).take(MAX_ANSWER).read_to_end(&mut bytes).await;
    // A full pipe would keep the program from ending.
    let _ = tokio::io::copy(&mut pipe, &mut tokio::io::sink()).await;
    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;
    use std::path::Path;

    fn launch(home: &Path) -> AccountLaunch {
        AccountLaunch {
            home: home.to_path_buf(),
            args: vec!["--first".into()],
            env: vec![
                ("APP_HOME".into(), home.to_string_lossy().into_owned()),
                ("APP_MODE".into(), "file".into()),
            ],
            secret: None,
            remove_env: vec!["APP_KEY".into(), "APP_MODE".into()],
        }
    }

    fn words(command: &Command) -> Vec<String> {
        let args = command.as_std().get_args();
        args.map(|arg| arg.to_string_lossy().into_owned()).collect()
    }

    fn variable(command: &Command, name: &str) -> Option<Option<String>> {
        command
            .as_std()
            .get_envs()
            .find(|(key, _)| *key == OsStr::new(name))
            .map(|(_, value)| value.map(|value| value.to_string_lossy().into_owned()))
    }

    #[test]
    fn an_acp_app_keeps_its_variables_but_not_a_credential_among_them() {
        let dir = tempfile::tempdir().unwrap();
        let env = [("APP_KEY", "made-up"), ("APP_COLOR", "off")]
            .map(|(name, value)| (name.to_owned(), value.to_owned()));
        let program = Program::Acp {
            resolution: Resolution::Executable("app".into()),
            env: env.into(),
        };
        let command = program
            .command(&launch(dir.path()), &["login".into()])
            .unwrap();
        assert_eq!(words(&command), ["--first", "login"]);
        assert_eq!(variable(&command, "APP_KEY"), Some(None));
        assert_eq!(variable(&command, "APP_COLOR"), Some(Some("off".into())));
        assert_eq!(command.as_std().get_current_dir(), Some(dir.path()));
        let gone = Program::Cli(Resolution::Unavailable);
        assert!(gone.command(&launch(dir.path()), &[]).is_err());
    }

    #[test]
    fn an_app_inside_wsl_is_given_the_account_too() {
        let home = PathBuf::from(r"C:\made-up\homes\one");
        let program = Program::Freehand(FreehandTarget::Wsl {
            wsl: "wsl.exe".into(),
            binary: "/usr/bin/freehand".into(),
        });
        let command = program.command(&launch(&home), &["login".into()]).unwrap();
        assert_eq!(
            words(&command),
            [
                "--",
                "env",
                "-u",
                "APP_KEY",
                "/usr/bin/freehand",
                "--first",
                "login"
            ]
        );
        let shared = variable(&command, "WSLENV").flatten().unwrap();
        let shared = shared.split(':').collect::<Vec<_>>();
        assert!(shared.contains(&"APP_HOME/p"), "a path is translated");
        assert!(shared.contains(&"APP_MODE"));
    }

    #[test]
    fn a_plugins_driver_runs_in_the_plugins_folder() {
        let home = tempfile::tempdir().unwrap();
        let program = Program::Plugin {
            driver: "driver".into(),
            args: vec!["--quiet".into()],
            dir: "plugin".into(),
        };
        let command = program
            .command(&launch(home.path()), &["login".into()])
            .unwrap();
        assert_eq!(words(&command), ["--quiet", "--first", "login"]);
        assert_eq!(variable(&command, "APP_KEY"), Some(None));
        assert_eq!(
            command.as_std().get_current_dir(),
            Some(Path::new("plugin"))
        );
    }

    #[tokio::test]
    async fn a_command_answers_or_is_ended() {
        let dir = tempfile::tempdir().unwrap();
        let program = Program::Cli(Resolution::Executable(env!("CARGO").into()));
        let launch = AccountLaunch {
            home: dir.path().into(),
            ..Default::default()
        };
        let limit = Duration::from_secs(20);
        let answer = program.run(&launch, &["--version"], limit).await.unwrap();
        assert!(answer.ok && answer.stdout.contains("cargo"));
        let refused = program.run(&launch, &["--no-such-flag"], limit).await;
        assert!(refused.is_ok_and(|answer| !answer.ok));
        let late = program.run(&launch, &["--version"], Duration::ZERO).await;
        assert!(late.is_err());
    }
}

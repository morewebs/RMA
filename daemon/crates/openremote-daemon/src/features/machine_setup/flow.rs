//! What happens to one host, from the first connection to its Apps.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use openremote_core::DeviceId;
use tokio::sync::Semaphore;
use uuid::Uuid;

use super::account::{Account, Installer, Seen};
use super::ssh::{self, HostKey, Keys, NOT_CONNECTED, Outcome, Scratch, Target, Trouble};
use super::{Problem, Run, Setup, Step};
use crate::shutdown::note;

const LOOK: Duration = Duration::from_secs(45);
const INSTALL: Duration = Duration::from_secs(15 * 60);
/// How long a machine that has just joined may take to come online.
const ONLINE: Duration = Duration::from_secs(90);

// How the installers end. `install.sh` and `install.ps1` use the same.
const UNSUPPORTED: i32 = 10;
const NEEDS_ADMINISTRATOR: i32 = 11;
const NOT_RUNNING: i32 = 12;
const NOT_JOINED: i32 = 13;
/// The host could not fetch the installer.
const NOT_FETCHED: i32 = 90;

pub(super) enum Begin {
    Connecting,
    Joined(DeviceId),
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Failure {
    pub problem: Option<Problem>,
    pub message: Option<String>,
    pub detail: Option<String>,
}

impl Failure {
    fn of(problem: Problem, detail: Option<String>) -> Self {
        Self {
            problem: Some(problem),
            message: None,
            detail,
        }
    }

    fn says(message: &str, detail: Option<String>) -> Self {
        Self {
            problem: None,
            message: Some(message.to_string()),
            detail,
        }
    }
}

enum Stop {
    Failed(Failure),
    /// The host is new here, and the user is asked about its key.
    Asked(HostKey),
}

impl From<Failure> for Stop {
    fn from(failure: Failure) -> Self {
        Stop::Failed(failure)
    }
}

/// Starts the work on `run`, which the caller holds. The run's lock keeps the
/// task from telling it anything before its handle is in place.
pub(super) fn spawn(setup: &Arc<Setup>, account: &Arc<dyn Account>, run: &mut Run, from: Begin) {
    let worker = Worker {
        setup: Arc::downgrade(setup),
        account: Arc::clone(account),
        turn: run.turn,
        host: run.host.clone(),
        apps: run.apps.clone(),
        confirmed: run.key.clone().filter(|_| run.trusted),
        program: (setup.program)(),
        gate: Arc::clone(&setup.gate),
    };
    run.task = Some(tokio::spawn(worker.work(from)).abort_handle());
}

struct Worker {
    setup: std::sync::Weak<Setup>,
    account: Arc<dyn Account>,
    turn: Uuid,
    host: String,
    apps: Vec<String>,
    confirmed: Option<HostKey>,
    program: Option<PathBuf>,
    gate: Arc<Semaphore>,
}

impl Worker {
    fn tell(&self, change: impl FnOnce(&mut Run)) {
        if let Some(setup) = self.setup.upgrade() {
            setup.tell(self.turn, change);
        }
    }

    fn step(&self, state: Step) {
        self.tell(|run| run.state = state);
    }

    async fn work(self, from: Begin) {
        match self.whole(from).await {
            Ok(()) => self.tell(|run| {
                run.state = Step::Ready;
                run.app = None;
            }),
            Err(Stop::Asked(key)) => self.tell(|run| {
                run.state = Step::ConfirmHost;
                run.fingerprint = Some(key.fingerprint.clone());
                run.key_type = Some(key.kind.clone());
                run.key = Some(key);
                run.trusted = false;
            }),
            Err(Stop::Failed(why)) => self.tell(|run| {
                run.state = Step::Failed;
                run.problem = why.problem;
                run.message = why.message;
                run.detail = why.detail;
            }),
        }
    }

    async fn whole(&self, from: Begin) -> Result<(), Stop> {
        let (device, joined_before) = match from {
            Begin::Joined(device) => (device, false),
            Begin::Connecting => {
                let _place = self.gate.acquire().await;
                self.over_ssh().await?
            }
        };
        self.tell(|run| {
            run.state = Step::Joining;
            run.device_id = Some(device);
        });
        self.online(device, joined_before).await?;
        for app in &self.apps {
            self.tell(|run| {
                run.state = Step::Apps;
                run.app = Some(app.clone());
            });
            // The machine works without it, and its page offers it again.
            if let Err(e) = self.account.install(device, app).await {
                note(&format!(
                    "rma: {app} was not installed on a new machine: {e}"
                ));
            }
        }
        Ok(())
    }

    /// Connects, installs RMA and has it join. The answer is the machine's
    /// device, and whether it had joined before.
    async fn over_ssh(&self) -> Result<(DeviceId, bool), Stop> {
        let failed = |what: &str| Failure::says(what, None);
        let program = self
            .program
            .clone()
            .ok_or_else(|| failed("This computer has no SSH. Install the OpenSSH client first"))?;
        let target =
            Target::read(&self.host).ok_or_else(|| failed("That is not an SSH address"))?;
        let scratch = Scratch::new().map_err(|e| {
            Failure::says("RMA could not write to this computer", Some(e.to_string()))
        })?;
        let confirmed = match &self.confirmed {
            Some(key) => {
                let file = scratch.known_hosts();
                std::fs::write(&file, format!("{}\n", key.line)).map_err(|e| {
                    Failure::says("RMA could not write to this computer", Some(e.to_string()))
                })?;
                Some(file)
            }
            None => None,
        };
        let ssh = Ssh {
            program,
            target,
            confirmed,
        };

        let system = self.system(&ssh).await?;
        let code = self.account.code(system.platform()).await;
        let code =
            code.map_err(|e| Failure::says("RMA Cloud gave no code for this machine", Some(e)))?;
        self.step(Step::Installing);
        let script = system.script(&code, &self.account.installer());
        let outcome = ssh.run(system.shell(), &script, INSTALL).await?;
        installed(&outcome).map_err(Stop::from)
    }

    /// The first connection: may RMA sign in, and what runs there.
    async fn system(&self, ssh: &Ssh) -> Result<System, Stop> {
        let outcome = ssh.run("uname -s -m", "", LOOK).await?;
        if outcome.code == Some(NOT_CONNECTED) {
            return Err(match ssh::trouble(&outcome.stderr) {
                Trouble::UnknownKey if ssh.confirmed.is_none() => self.look(ssh).await,
                trouble => not_connected(trouble, &outcome.stderr).into(),
            });
        }
        if let Some(system) = System::from_uname(&outcome.stdout) {
            return system.map_err(Stop::from);
        }
        let outcome = ssh.run("cmd /c ver", "", LOOK).await?;
        if outcome.stdout.contains("Windows") {
            return Ok(System::Windows);
        }
        let said = ssh::last_words(&outcome.stdout);
        Err(Failure::of(Problem::Unsupported, said).into())
    }

    /// The key of a host that ssh does not know, to ask the user about.
    async fn look(&self, ssh: &Ssh) -> Stop {
        let read = async {
            let scratch = Scratch::new()?;
            let file = scratch.known_hosts();
            let keys = Keys::Look { into: &file };
            let run = ssh::run(&ssh.program, &ssh.target, keys, "exit 0", "", LOOK);
            let outcome = run.await?;
            let key = std::fs::read_to_string(&file).unwrap_or_default();
            Ok::<_, std::io::Error>((outcome.unwrap_or_default(), HostKey::read(&key)))
        };
        match read.await {
            Ok((_, Some(key))) => Stop::Asked(key),
            Ok((outcome, None)) => match ssh::trouble(&outcome.stderr) {
                // It was the key of a jump host, which the user's own config
                // puts in between.
                Trouble::UnknownKey => Failure::says(
                    "SSH does not know a host on the way to it. Connect once from your terminal, then try again",
                    None,
                ),
                trouble => not_connected(trouble, &outcome.stderr),
            }
            .into(),
            Err(e) => Failure::says("SSH did not start", Some(e.to_string())).into(),
        }
    }

    async fn online(&self, device: DeviceId, joined_before: bool) -> Result<(), Failure> {
        let deadline = tokio::time::Instant::now() + ONLINE;
        loop {
            let seen = self.account.seen(device);
            if seen == Seen::Online {
                return Ok(());
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(if seen == Seen::Unknown && joined_before {
                    Failure::says(
                        "It belongs to another moreweb account. Uninstall RMA there, then try again",
                        None,
                    )
                } else {
                    Failure::of(Problem::NotRunning, None)
                });
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }
}

struct Ssh {
    program: PathBuf,
    target: Target,
    confirmed: Option<PathBuf>,
}

impl Ssh {
    async fn run(&self, command: &str, input: &str, limit: Duration) -> Result<Outcome, Failure> {
        let keys = Keys::Known {
            confirmed: self.confirmed.as_deref(),
        };
        match ssh::run(&self.program, &self.target, keys, command, input, limit).await {
            Ok(Some(outcome)) => Ok(outcome),
            Ok(None) => Err(Failure::of(Problem::Unreachable, None)),
            Err(e) => Err(Failure::says("SSH did not start", Some(e.to_string()))),
        }
    }
}

fn not_connected(trouble: Trouble, stderr: &str) -> Failure {
    let problem = match trouble {
        Trouble::KeyChanged => Problem::KeyChanged,
        Trouble::Refused => Problem::Refused,
        Trouble::Password => Problem::Password,
        Trouble::Unreachable => {
            return Failure::of(Problem::Unreachable, ssh::last_words(stderr));
        }
        Trouble::UnknownKey | Trouble::Other => {
            return Failure::says("SSH could not connect", ssh::last_words(stderr));
        }
    };
    Failure::of(problem, None)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum System {
    Linux,
    Mac,
    Windows,
}

impl System {
    /// None: that was no answer of `uname`.
    pub fn from_uname(said: &str) -> Option<Result<Self, Failure>> {
        // What a login script prints comes first.
        let line = said.lines().map(str::trim).rfind(|line| !line.is_empty())?;
        let (system, arch) = line.split_once(' ')?;
        let windows = ["MINGW", "MSYS", "CYGWIN"];
        if windows.iter().any(|name| system.starts_with(name)) {
            return Some(Ok(System::Windows));
        }
        match (system, arch) {
            ("Linux", "x86_64" | "amd64" | "aarch64" | "arm64") => Some(Ok(System::Linux)),
            ("Darwin", _) => Some(Ok(System::Mac)),
            ("Linux" | "FreeBSD" | "OpenBSD" | "NetBSD" | "SunOS" | "DragonFly", _) => Some(Err(
                Failure::of(Problem::Unsupported, Some(line.chars().take(80).collect())),
            )),
            _ => None,
        }
    }

    fn platform(self) -> &'static str {
        match self {
            System::Linux => "linux",
            System::Mac => "macos",
            System::Windows => "windows",
        }
    }

    fn shell(self) -> &'static str {
        match self {
            System::Windows => {
                "powershell -NoProfile -NonInteractive -ExecutionPolicy Bypass -OutputFormat Text -Command -"
            }
            _ => "sh -s",
        }
    }

    /// What the host runs. It arrives on its standard input, so the code to
    /// join with is on no command line there.
    pub fn script(self, code: &str, installer: &Installer) -> String {
        let mut said = vec![("RMA_CODE", code), ("RMA_SETUP", "ssh")];
        said.extend(installer.environment.iter().map(|(k, v)| (*k, v.as_str())));
        let from = installer.from.trim_end_matches('/');
        if self == System::Windows {
            let quote = |value: &str| format!("'{}'", value.replace('\'', "''"));
            let set: String = said
                .iter()
                .map(|(name, value)| format!("$env:{name}={}; ", quote(value)))
                .collect();
            let url = quote(&format!("{from}/install.ps1"));
            // One line: PowerShell reads its input line by line.
            return format!(
                "{set}$ProgressPreference='SilentlyContinue'; \
                 [Net.ServicePointManager]::SecurityProtocol='Tls12'; \
                 try {{ $rma = Invoke-RestMethod -UseBasicParsing {url} }} \
                 catch {{ [Console]::Error.WriteLine($_.Exception.Message); exit {NOT_FETCHED} }}; \
                 Invoke-Expression $rma; exit $LASTEXITCODE\n"
            );
        }
        let quote = |value: &str| format!("'{}'", value.replace('\'', r"'\''"));
        let set: String = said
            .iter()
            .map(|(name, value)| format!("{name}={}; export {name}\n", quote(value)))
            .collect();
        let url = quote(&format!("{from}/install.sh"));
        format!(
            "{set}rma=$(curl -fsSL {url}) || exit {NOT_FETCHED}\nprintf '%s\\n' \"$rma\" | sh\nexit $?\n"
        )
    }
}

/// What the installer said, once it ended.
pub(super) fn installed(outcome: &Outcome) -> Result<(DeviceId, bool), Failure> {
    let said = || ssh::last_words(&outcome.stderr);
    let value = |name: &str| {
        let mut lines = outcome.stdout.lines().rev();
        lines.find_map(|line| line.trim().strip_prefix(name)?.strip_prefix('='))
    };
    match outcome.code {
        Some(0) => {
            let device = value("RMA_DEVICE").and_then(DeviceId::parse);
            let device =
                device.ok_or_else(|| Failure::says("The installer did not finish", said()))?;
            Ok((device, value("RMA_JOINED") == Some("before")))
        }
        Some(NOT_CONNECTED) => Err(Failure::of(Problem::Unreachable, said())),
        Some(UNSUPPORTED) => Err(Failure::of(Problem::Unsupported, said())),
        Some(NEEDS_ADMINISTRATOR) => Err(Failure::of(Problem::Sudo, said())),
        Some(NOT_RUNNING) => Err(Failure::of(Problem::NotRunning, said())),
        Some(NOT_JOINED) => Err(Failure::says("It could not join your Cloud", said())),
        Some(NOT_FETCHED) => Err(Failure::says("It could not download RMA", said())),
        _ => Err(Failure::says("The installer did not finish", said())),
    }
}

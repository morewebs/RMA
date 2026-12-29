//! `openremote-daemon keep`: what a service manager runs on a machine.
//!
//! The installed program stays where it is and only starts the daemon: its own
//! release, or a newer one under `versions/` that an update left there. A new
//! release has to come online within [`TRIAL`]. If it does not, the one before
//! it runs again, so a broken release never costs anyone their machine.
//!
//! ```text
//! <root>/bin/openremote-daemon             the installed program
//! <root>/versions/<release>/openremote-daemon
//! <root>/keep.json    what runs, and how the last update went (written here)
//! <root>/next.json    the release to change to (written by the daemon)
//! <root>/online       the trial that came online (written by the daemon)
//! <root>/log/         what the daemon said
//! ```

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use openremote_core::{RELEASE, fsx, now_ms};
use serde::{Deserialize, Serialize};

use crate::app_updates::{is_newer_version, parse_stable_version};
use crate::shutdown::{self, note};

/// The daemon's exit code for "start me again now": a restart that was asked
/// for, or a new release to change to.
pub const HAND_OVER: u8 = 75;
/// The daemon's code for a computer that is in no Cloud. Another start would
/// say the same.
const NOT_ENROLLED: i32 = 78;

/// How long a new release may take to come online.
const TRIAL: Duration = Duration::from_secs(120);
/// How often a trial may start again after the computer went down during one.
const TRIAL_STARTS: u32 = 3;
const LOOK_EVERY: Duration = Duration::from_millis(200);
/// How long the daemon may take to leave by itself.
const LEAVE_WITHIN: Duration = Duration::from_secs(20);
const FIRST_PAUSE: Duration = Duration::from_secs(2);
const LONGEST_PAUSE: Duration = Duration::from_secs(60);
/// A daemon that ran this long was well, so its next pause is short again.
const RAN_WELL: Duration = Duration::from_secs(60);
const LOG_BYTES: u64 = 2 * 1024 * 1024;

const ROOT_ENV: &str = "OPENREMOTE_KEPT";
const BOOT_ENV: &str = "OPENREMOTE_KEPT_BOOT";
const TRIAL_ENV: &str = "OPENREMOTE_KEPT_TRIAL";
const TRIAL_MS_ENV: &str = "OPENREMOTE_KEPT_TRIAL_MS";

const PROGRAM: &str = if cfg!(windows) {
    "openremote-daemon.exe"
} else {
    "openremote-daemon"
};

/// What runs, as `keep.json` holds it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    /// The release under `versions/` in use. None is the installed program.
    #[serde(default)]
    pub current: Option<String>,
    #[serde(default)]
    pub trying: Option<Trying>,
    /// The last update, when it did not come online.
    #[serde(default)]
    pub failed: Option<Failed>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trying {
    pub version: String,
    pub starts: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Failed {
    pub version: String,
    pub back_on: String,
    pub at_ms: i64,
}

#[derive(Serialize, Deserialize)]
struct Next {
    version: String,
}

/// Where a kept daemon and its releases live.
#[derive(Clone, Debug)]
pub struct Place {
    root: PathBuf,
}

impl Place {
    pub fn at(root: PathBuf) -> Self {
        Self { root }
    }

    /// Around the installed program, `<root>/bin/openremote-daemon`.
    fn of(program: &Path) -> Option<Self> {
        let bin = program.parent()?;
        (bin.file_name()? == "bin").then_some(Self::at(bin.parent()?.to_path_buf()))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn versions(&self) -> PathBuf {
        self.root.join("versions")
    }

    /// Where the program of one release belongs.
    pub fn program(&self, version: &str) -> PathBuf {
        self.versions().join(version).join(PROGRAM)
    }

    pub fn record(&self) -> Record {
        read_json(&self.root.join("keep.json")).unwrap_or_default()
    }

    fn save(&self, record: &Record) {
        let bytes = serde_json::to_vec_pretty(record).unwrap_or_default();
        if let Err(e) = fsx::write_private(&self.root.join("keep.json"), &bytes) {
            note(&format!("rma: could not write keep.json: {e}"));
        }
    }

    /// The release to change to at the next start. Its program must be in place.
    pub fn change_to(&self, version: &str) -> io::Result<()> {
        let bytes = serde_json::to_vec(&Next {
            version: version.to_string(),
        })?;
        fsx::write_private(&self.root.join("next.json"), &bytes)
    }

    fn take_next(&self) -> Option<String> {
        let file = self.root.join("next.json");
        let next: Option<Next> = read_json(&file);
        let _ = fs::remove_file(file);
        parse_stable_version(&next?.version)
    }

    /// The end of the daemon's log, whole lines only.
    pub fn log_tail(&self, most: u64) -> io::Result<String> {
        let mut text = tail(&log_file(&self.root), most)?;
        let left = most.saturating_sub(text.len() as u64);
        if left > 0 {
            let older = tail(&older_log(&self.root), left).unwrap_or_default();
            text.insert_str(0, &older);
        }
        Ok(text)
    }

    /// What to start now. Decides and writes down everything about an update.
    fn next_run(&self, data_dir: &Path) -> Run {
        let mut record = self.record();
        if let Some(version) = self.take_next() {
            record.failed = None;
            record.trying = Some(Trying { version, starts: 0 });
        }
        if let Some(trying) = &mut record.trying {
            if trying.starts < TRIAL_STARTS && self.program(&trying.version).is_file() {
                if trying.starts == 0 {
                    self.copy_state(data_dir);
                }
                trying.starts += 1;
                let version = trying.version.clone();
                self.save(&record);
                let sign = format!("{version} {} {}", std::process::id(), now_ms());
                return Run {
                    program: Some(self.program(&version)),
                    trial: Some(sign),
                };
            }
            self.save(&record);
            self.go_back(data_dir);
            record = self.record();
        }
        Run {
            program: record
                .current
                .map(|version| self.program(&version))
                .filter(|program| program.is_file()),
            trial: None,
        }
    }

    fn came_online(&self, sign: &str) -> bool {
        fs::read_to_string(self.root.join("online")).is_ok_and(|said| said == sign)
    }

    /// The release on trial is the one in use from now on.
    fn keep_new(&self) {
        let mut record = self.record();
        let Some(trying) = record.trying.take() else {
            return;
        };
        tell(&format!("rma: {} is online", trying.version));
        record.current = Some(trying.version.clone());
        self.save(&record);
        let _ = fs::remove_file(self.root.join("online"));
        let _ = fs::remove_file(self.state_copy());
        for entry in fs::read_dir(self.versions())
            .into_iter()
            .flatten()
            .flatten()
        {
            let name = entry.file_name();
            let release = name.to_string_lossy();
            // A newer one is on its way here: the next update may already
            // have begun.
            if release != trying.version && !is_newer_version(&trying.version, &release) {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
    }

    /// The release on trial did not come online: the one before it runs again.
    fn go_back(&self, data_dir: &Path) {
        let mut record = self.record();
        let Some(trying) = record.trying.take() else {
            return;
        };
        let back_on = record
            .current
            .clone()
            .unwrap_or_else(|| RELEASE.to_string());
        tell(&format!(
            "rma: {} did not come online, going back to {back_on}",
            trying.version
        ));
        record.failed = Some(Failed {
            version: trying.version.clone(),
            back_on,
            at_ms: now_ms(),
        });
        self.save(&record);
        self.restore_state(data_dir);
        let _ = fs::remove_dir_all(self.versions().join(trying.version));
    }

    /// The release in use cannot even be started any more.
    fn use_installed(&self) {
        let mut record = self.record();
        record.current = None;
        self.save(&record);
    }

    fn state_copy(&self) -> PathBuf {
        self.root.join("state-before.json")
    }

    fn copy_state(&self, data_dir: &Path) {
        if let Ok(bytes) = fs::read(data_dir.join("state.json")) {
            let _ = fsx::write_private(&self.state_copy(), &bytes);
        }
    }

    /// A release refuses state that a newer one brought up to date, so going
    /// back over such a change takes the state from before it. What the new
    /// release wrote stays beside it.
    fn restore_state(&self, data_dir: &Path) {
        let (copy, state) = (self.state_copy(), data_dir.join("state.json"));
        if let (Some(before), Some(after)) = (schema(&copy), schema(&state)) {
            if after > before {
                let aside = data_dir.join(format!("state.json.schema-{after}"));
                if fs::rename(&state, aside).is_ok() {
                    if let Ok(bytes) = fs::read(&copy) {
                        let _ = fsx::write_private(&state, &bytes);
                    }
                }
            }
        }
        let _ = fs::remove_file(copy);
    }
}

struct Run {
    /// None starts the installed program itself.
    program: Option<PathBuf>,
    /// What the daemon writes to `online`, for a release on trial.
    trial: Option<String>,
}

fn read_json<T: serde::de::DeserializeOwned>(file: &Path) -> Option<T> {
    serde_json::from_slice(&fs::read(file).ok()?).ok()
}

fn schema(state: &Path) -> Option<u64> {
    let state: serde_json::Value = read_json(state)?;
    Some(state["schema_version"].as_u64().unwrap_or(0))
}

/// Runs until the service manager stops it. `--boot` says that it is started
/// with the computer, before anybody signs in.
pub fn run(args: &[String], data_dir: &Path) -> ExitCode {
    let boot = match args {
        [] => false,
        [flag] if flag == "--boot" => true,
        _ => {
            note("usage: openremote-daemon keep [--boot]");
            return ExitCode::from(2);
        }
    };
    let installed = match std::env::current_exe() {
        Ok(program) => program,
        Err(e) => {
            note(&format!("rma: cannot find its own program: {e}"));
            return ExitCode::FAILURE;
        }
    };
    let Some(place) = Place::of(&installed) else {
        note("rma: `keep` runs from the bin folder an install made");
        return ExitCode::from(2);
    };
    let only = match hold(&place) {
        Ok(Some(lock)) => lock,
        Ok(None) => {
            note("rma: already running here");
            return ExitCode::SUCCESS;
        }
        Err(e) => {
            note(&format!("rma: cannot use {}: {e}", place.root.display()));
            return ExitCode::FAILURE;
        }
    };
    stop::listen();
    shutdown::hold_children();
    let log = Arc::clone(LOG.get_or_init(|| Arc::new(Log::open(&place.root))));
    let trial = std::env::var(TRIAL_MS_ENV)
        .ok()
        .and_then(|ms| ms.parse().ok())
        .map_or(TRIAL, Duration::from_millis);
    let mut pause = FIRST_PAUSE;
    let code = loop {
        let run = place.next_run(data_dir);
        let program = run.program.as_deref().unwrap_or(&installed);
        let started = Instant::now();
        let ended = match start(&place, program, &run, boot, &log) {
            Ok(child) => watch(child, &place, &run, trial),
            Err(e) => {
                tell(&format!("rma: cannot start {}: {e}", program.display()));
                if run.program.is_some() && run.trial.is_none() {
                    place.use_installed();
                }
                Ended::Left(None)
            }
        };
        match ended {
            Ended::Stopped => break ExitCode::SUCCESS,
            Ended::NotOnline => place.go_back(data_dir),
            Ended::Left(Some(code)) if code == i32::from(HAND_OVER) => {}
            Ended::Left(_) if run.trial.is_some() && place.record().trying.is_some() => {
                place.go_back(data_dir);
            }
            // Only systemd can be told a code to stop at. The others start what
            // failed again, and leave what ended well.
            Ended::Left(Some(NOT_ENROLLED)) if cfg!(target_os = "linux") => {
                break ExitCode::from(NOT_ENROLLED as u8);
            }
            Ended::Left(Some(NOT_ENROLLED)) => break ExitCode::SUCCESS,
            Ended::Left(_) => {
                if started.elapsed() > RAN_WELL {
                    pause = FIRST_PAUSE;
                }
                if stop::within(pause) {
                    break ExitCode::SUCCESS;
                }
                pause = (pause * 2).min(LONGEST_PAUSE);
            }
        }
    };
    drop(only);
    code
}

/// One keeper for one place: a second would run a second daemon.
fn hold(place: &Place) -> io::Result<Option<File>> {
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(place.root.join("keep.lock"))?;
    match fs2::FileExt::try_lock_exclusive(&lock) {
        Ok(()) => Ok(Some(lock)),
        Err(e) if e.raw_os_error() == fs2::lock_contended_error().raw_os_error() => Ok(None),
        Err(e) => Err(e),
    }
}

fn start(
    place: &Place,
    program: &Path,
    run: &Run,
    boot: bool,
    log: &Arc<Log>,
) -> io::Result<Child> {
    let mut command = Command::new(program);
    command
        .arg("agent")
        .env(ROOT_ENV, &place.root)
        .env(BOOT_ENV, if boot { "1" } else { "0" })
        .env_remove(TRIAL_ENV)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    if let Some(sign) = &run.trial {
        command.env(TRIAL_ENV, sign);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(openremote_harness::creation_flags());
    }
    let mut child = command.spawn()?;
    if let Some(said) = child.stderr.take() {
        let log = Arc::clone(log);
        std::thread::spawn(move || {
            let mut said = BufReader::new(said);
            let mut line = Vec::new();
            while matches!(said.read_until(b'\n', &mut line), Ok(read) if read > 0) {
                log.line(String::from_utf8_lossy(&line).trim_end());
                line.clear();
            }
        });
    }
    Ok(child)
}

enum Ended {
    /// The service manager stops us.
    Stopped,
    /// The daemon left by itself.
    Left(Option<i32>),
    /// A release on trial took too long.
    NotOnline,
}

fn watch(mut child: Child, place: &Place, run: &Run, trial: Duration) -> Ended {
    let started = Instant::now();
    let mut sign = run.trial.as_deref();
    loop {
        if let Ok(Some(status)) = child.try_wait() {
            // It came online and left for the next release between two looks.
            if status.code() == Some(i32::from(HAND_OVER))
                && sign.is_some_and(|sign| place.came_online(sign))
            {
                place.keep_new();
            }
            // A computer going down tells the daemon and us at once, and the
            // daemon may hear it first. That says nothing about its release.
            let going_down =
                status.code() != Some(i32::from(HAND_OVER)) && stop::within(LOOK_EVERY);
            return if going_down {
                Ended::Stopped
            } else {
                Ended::Left(status.code())
            };
        }
        if stop::within(LOOK_EVERY) {
            end(&mut child);
            return Ended::Stopped;
        }
        if let Some(waited_for) = sign {
            if place.came_online(waited_for) {
                place.keep_new();
                sign = None;
            } else if started.elapsed() > trial {
                end(&mut child);
                return Ended::NotOnline;
            }
        }
    }
}

/// Lets the daemon end its chats, then makes sure that it is gone. On Windows
/// its own job object ends what it started.
fn end(child: &mut Child) {
    #[cfg(unix)]
    {
        stop::ask(child.id());
        let asked = Instant::now();
        while asked.elapsed() < LEAVE_WITHIN {
            if matches!(child.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(LOOK_EVERY);
        }
    }
    #[cfg(not(unix))]
    let _ = LEAVE_WITHIN;
    let _ = child.kill();
    let _ = child.wait();
}

/// The service manager's wish to stop, as a signal. Windows has none: there the
/// keeper is ended, and the daemon ends with its job object.
mod stop {
    use super::{AtomicBool, Duration, Instant, Ordering};

    static ASKED: AtomicBool = AtomicBool::new(false);

    #[cfg(unix)]
    extern "C" fn asked(_: libc::c_int) {
        ASKED.store(true, Ordering::SeqCst);
    }

    pub fn listen() {
        #[cfg(unix)]
        #[allow(unsafe_code)]
        // SAFETY: the handler only stores to an atomic, which a signal handler may do.
        unsafe {
            let handler = asked as extern "C" fn(libc::c_int) as libc::sighandler_t;
            libc::signal(libc::SIGTERM, handler);
            libc::signal(libc::SIGINT, handler);
        }
    }

    /// Waits this long, or until we are to stop. True when we are.
    pub fn within(time: Duration) -> bool {
        let until = Instant::now() + time;
        loop {
            if ASKED.load(Ordering::SeqCst) {
                return true;
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            std::thread::sleep(left.min(super::LOOK_EVERY));
        }
    }

    #[cfg(unix)]
    #[allow(unsafe_code)]
    pub fn ask(pid: u32) {
        // SAFETY: a signal to our own child, which we have not waited for yet.
        unsafe {
            libc::kill(pid as libc::pid_t, libc::SIGTERM);
        }
    }
}

fn log_file(root: &Path) -> PathBuf {
    root.join("log").join("daemon.log")
}

fn older_log(root: &Path) -> PathBuf {
    root.join("log").join("daemon.log.1")
}

/// The last `most` bytes of a file, from the start of a line.
fn tail(file: &Path, most: u64) -> io::Result<String> {
    let mut file = File::open(file)?;
    let size = file.metadata()?.len();
    let from = size.saturating_sub(most);
    file.seek(SeekFrom::Start(from))?;
    let mut bytes = Vec::new();
    file.take(most).read_to_end(&mut bytes)?;
    let text = String::from_utf8_lossy(&bytes);
    Ok(match text.split_once('\n') {
        Some((_, rest)) if from > 0 => rest.to_string(),
        _ => text.into_owned(),
    })
}

/// What the daemon says goes on to the service manager and to a file, because
/// not every system's service manager keeps it.
struct Log {
    root: PathBuf,
    file: Mutex<Option<(File, u64)>>,
}

impl Log {
    fn open(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            file: Mutex::new(Self::file(root)),
        }
    }

    fn file(root: &Path) -> Option<(File, u64)> {
        let path = log_file(root);
        fsx::create_private_dir(path.parent()?).ok()?;
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .ok()?;
        let size = file.metadata().ok()?.len();
        Some((file, size))
    }

    fn line(&self, said: &str) {
        note(said);
        let line = format!(
            "{} {said}\n",
            chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ")
        );
        let mut held = self.file.lock().unwrap_or_else(|e| e.into_inner());
        if held.as_ref().is_some_and(|(_, size)| *size > LOG_BYTES) {
            *held = None;
            let _ = fs::rename(log_file(&self.root), older_log(&self.root));
            *held = Self::file(&self.root);
        }
        if let Some((file, size)) = held.as_mut() {
            if file.write_all(line.as_bytes()).is_ok() {
                *size += line.len() as u64;
            }
        }
    }
}

/// The keeper's own log: one process keeps one place.
static LOG: OnceLock<Arc<Log>> = OnceLock::new();

/// What the keeper itself has to say, where the daemon's words are too.
fn tell(said: &str) {
    match LOG.get() {
        Some(log) => log.line(said),
        None => note(said),
    }
}

/// What a daemon that is kept knows about its keeper.
pub struct Kept {
    pub place: Place,
    /// Started with the computer, not when somebody signs in.
    pub boot: bool,
    trial: Option<String>,
}

impl Kept {
    /// Tells the keeper that this release came online.
    pub fn online(&self) -> io::Result<()> {
        match &self.trial {
            Some(sign) => fsx::write_private(&self.place.root.join("online"), sign.as_bytes()),
            None => Ok(()),
        }
    }

    pub fn on_trial(&self) -> bool {
        self.trial.is_some()
    }
}

/// None for a daemon that something else started.
pub fn kept() -> Option<&'static Kept> {
    static KEPT: OnceLock<Option<Kept>> = OnceLock::new();
    KEPT.get_or_init(|| {
        let root = std::env::var_os(ROOT_ENV).filter(|root| !root.is_empty())?;
        Some(Kept {
            place: Place::at(PathBuf::from(root)),
            boot: std::env::var(BOOT_ENV).is_ok_and(|boot| boot == "1"),
            trial: std::env::var(TRIAL_ENV).ok(),
        })
    })
    .as_ref()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Home {
        dir: tempfile::TempDir,
        place: Place,
    }

    impl Home {
        fn new() -> Self {
            let dir = tempfile::TempDir::new().unwrap();
            let place = Place::at(dir.path().join("rma"));
            fs::create_dir_all(dir.path().join("data")).unwrap();
            fs::create_dir_all(place.root()).unwrap();
            Self { dir, place }
        }

        fn data(&self) -> PathBuf {
            self.dir.path().join("data")
        }

        fn download(&self, version: &str) {
            let program = self.place.program(version);
            fs::create_dir_all(program.parent().unwrap()).unwrap();
            fs::write(program, b"program").unwrap();
        }

        fn state(&self, schema: u32, word: &str) {
            let json = format!(r#"{{"schema_version":{schema},"word":"{word}"}}"#);
            fs::write(self.data().join("state.json"), json).unwrap();
        }
    }

    #[test]
    fn a_release_that_comes_online_stays() {
        let home = Home::new();
        let place = &home.place;
        assert!(place.next_run(&home.data()).program.is_none());

        home.download("9.0.0");
        place.change_to("9.0.0").unwrap();
        let run = place.next_run(&home.data());
        assert_eq!(run.program, Some(place.program("9.0.0")));
        let sign = run.trial.expect("a new release is on trial");
        assert!(!place.came_online(&sign));
        fs::write(place.root().join("online"), &sign).unwrap();
        assert!(place.came_online(&sign));
        place.keep_new();

        home.download("8.0.0");
        home.download("9.1.0");
        place.change_to("9.1.0").unwrap();
        place.next_run(&home.data());
        place.keep_new();
        let run = place.next_run(&home.data());
        assert_eq!(run.program, Some(place.program("9.1.0")));
        assert!(run.trial.is_none());
        assert!(!place.program("9.0.0").exists());
        assert!(!place.program("8.0.0").exists());
        assert_eq!(place.record().failed, None);
    }

    #[test]
    fn a_release_that_comes_online_leaves_the_next_download_alone() {
        let home = Home::new();
        let place = &home.place;
        home.download("9.0.0");
        place.change_to("9.0.0").unwrap();
        place.next_run(&home.data());
        home.download("8.0.0");
        home.download("9.0.1");
        place.keep_new();
        assert!(place.program("9.0.0").exists());
        assert!(place.program("9.0.1").exists());
        assert!(!place.program("8.0.0").exists());
    }

    #[test]
    fn a_release_that_does_not_come_online_goes_back() {
        let home = Home::new();
        let place = &home.place;
        home.download("9.0.0");
        place.change_to("9.0.0").unwrap();
        place.next_run(&home.data());
        place.keep_new();

        home.state(1, "before");
        home.download("9.1.0");
        place.change_to("9.1.0").unwrap();
        place.next_run(&home.data());
        home.state(2, "after");
        place.go_back(&home.data());

        let run = place.next_run(&home.data());
        assert_eq!(run.program, Some(place.program("9.0.0")));
        assert!(run.trial.is_none());
        let failed = place.record().failed.unwrap();
        assert_eq!((&*failed.version, &*failed.back_on), ("9.1.0", "9.0.0"));
        let state = fs::read_to_string(home.data().join("state.json")).unwrap();
        assert!(state.contains("before"), "{state}");
        assert!(home.data().join("state.json.schema-2").is_file());
    }

    #[test]
    fn state_of_the_same_schema_is_left_alone() {
        let home = Home::new();
        home.state(1, "before");
        home.download("9.0.0");
        home.place.change_to("9.0.0").unwrap();
        home.place.next_run(&home.data());
        home.state(1, "after");
        home.place.go_back(&home.data());
        let state = fs::read_to_string(home.data().join("state.json")).unwrap();
        assert!(state.contains("after"), "{state}");
        assert_eq!(home.place.record().failed.unwrap().back_on, RELEASE);
    }

    #[test]
    fn a_trial_the_computer_interrupts_is_tried_again_and_not_for_ever() {
        let home = Home::new();
        home.download("9.0.0");
        home.place.change_to("9.0.0").unwrap();
        for _ in 0..TRIAL_STARTS {
            assert!(home.place.next_run(&home.data()).trial.is_some());
        }
        let run = home.place.next_run(&home.data());
        assert!(run.trial.is_none() && run.program.is_none());
        assert!(home.place.record().failed.is_some());
    }

    #[test]
    fn only_a_release_that_is_there_is_started() {
        let home = Home::new();
        home.place.change_to("9.0.0").unwrap();
        assert!(home.place.next_run(&home.data()).program.is_none());
        assert_eq!(home.place.record().failed.unwrap().version, "9.0.0");
        fs::write(
            home.place.root().join("next.json"),
            br#"{"version":"../../other"}"#,
        )
        .unwrap();
        assert!(home.place.next_run(&home.data()).program.is_none());
        assert_eq!(home.place.record().trying, None);
    }

    #[test]
    fn one_keeper_for_one_place() {
        let home = Home::new();
        let first = hold(&home.place).unwrap();
        assert!(first.is_some());
        assert!(hold(&home.place).unwrap().is_none());
        drop(first);
        assert!(hold(&home.place).unwrap().is_some());
    }

    #[test]
    fn the_log_starts_over_and_reads_across_both_files() {
        let home = Home::new();
        let log = Log::open(home.place.root());
        log.line("first");
        fs::write(older_log(home.place.root()), "older\n").unwrap();
        log.line("second");
        let text = home.place.log_tail(4096).unwrap();
        let words: Vec<_> = text
            .lines()
            .filter_map(|line| line.split_whitespace().last())
            .collect();
        assert_eq!(words, ["older", "first", "second"]);
        let last = home.place.log_tail(30).unwrap();
        assert!(last.trim_end().ends_with("second") && !last.contains("first"));

        *log.file.lock().unwrap() = Log::file(home.place.root()).map(|(f, _)| (f, LOG_BYTES + 1));
        log.line("third");
        assert!(
            tail(&older_log(home.place.root()), 4096)
                .unwrap()
                .contains("second")
        );
        assert!(
            !tail(&log_file(home.place.root()), 4096)
                .unwrap()
                .contains("second")
        );
    }

    #[test]
    fn a_place_is_around_a_bin_folder() {
        let root = Path::new("somewhere").join("rma");
        let place = Place::of(&root.join("bin").join(PROGRAM)).unwrap();
        assert_eq!(place.root(), root);
        assert!(Place::of(&root.join("target").join(PROGRAM)).is_none());
    }
}

//! Terminals: shells of this computer that a person uses from any of their
//! devices. A shell belongs to this process, not to who looks at it, so it
//! runs on when a console closes or its link drops, and what it wrote is there
//! when somebody comes back.
//!
//! Everything a console asks is one short exchange. It reads what came after
//! a place it knows ([`Terminal::read`], after waiting in
//! [`Terminal::news`]), and sends what was typed in numbered parts
//! ([`Terminal::write`]), so an answer that got lost can be asked for again
//! without typing anything twice.

mod backlog;
mod open;
mod order;
mod scan;
mod start;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use std::time::{Duration, Instant, SystemTime};

use serde::Serialize;
use tokio::sync::watch;

use backlog::Backlog;
use order::Order;
use scan::Scan;
pub use start::{ShellChoice, shells};

/// More than anybody keeps open, fewer than would trouble the computer.
const MOST: usize = 32;
/// How long an ended one can still be read.
const KEEP_ENDED: Duration = Duration::from_secs(60 * 60);

#[derive(Debug, thiserror::Error)]
pub enum TerminalError {
    #[error("This terminal is closed.")]
    Gone,
    #[error("{0} is not there.")]
    NoFolder(String),
    #[error("{MOST} terminals are open on this computer. Close one first.")]
    TooMany,
    #[error("This computer cannot open that shell.")]
    NoShell,
    #[error("The shell did not start: {0}")]
    Failed(String),
}

impl TerminalError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Gone => "gone",
            Self::NoFolder(_) => "missing",
            Self::TooMany => "too-many",
            Self::NoShell | Self::Failed(_) => "failed",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Size {
    pub cols: u16,
    pub rows: u16,
}

impl Size {
    /// A size a shell can work with, whatever was asked for.
    pub fn sane(cols: u16, rows: u16) -> Self {
        Self {
            cols: cols.clamp(2, 1000),
            rows: rows.clamp(1, 500),
        }
    }
}

/// One terminal, for a list of them.
#[derive(Clone, Debug, Serialize)]
pub struct View {
    pub id: String,
    /// What the shell or the program in it calls itself, else the shell's name.
    pub title: String,
    pub shell: String,
    /// The folder it was opened in.
    pub folder: String,
    pub opened_ms: u64,
    #[serde(flatten)]
    pub size: Size,
    /// Set once it is over: the exit code, or -1 when it was ended.
    pub ended: Option<i64>,
    /// A program runs in it. `None` where this computer cannot tell.
    pub busy: Option<bool>,
}

/// What a console draws next.
#[derive(Debug)]
pub struct Output {
    /// The screen has to be emptied first: this does not follow what it has.
    pub afresh: bool,
    pub from: u64,
    pub next: u64,
    /// Changes with the title, the size and the end.
    pub about: u64,
    pub view: View,
    pub bytes: Vec<u8>,
}

/// Where the output ends, and how often what is known about it changed.
type News = (u64, u64);

struct State {
    backlog: Backlog,
    scan: Scan,
    order: Order,
    size: Size,
    about: u64,
    ended: Option<(i64, Instant)>,
}

/// The shell's process and its screen, as far as they can be acted on.
trait Hold: Send {
    fn resize(&self, size: Size);
    fn busy(&self) -> Option<bool>;
    fn end(&mut self);
}

pub struct Terminal {
    id: String,
    shell: String,
    folder: PathBuf,
    opened: SystemTime,
    state: Mutex<State>,
    news: watch::Sender<News>,
    typed: Mutex<Option<mpsc::Sender<Vec<u8>>>>,
    hold: Mutex<Option<Box<dyn Hold>>>,
}

fn lock<T>(held: &Mutex<T>) -> MutexGuard<'_, T> {
    held.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Terminal {
    fn new(shell: String, folder: &Path, size: Size) -> Self {
        Self {
            id: uuid::Uuid::new_v4().simple().to_string(),
            shell,
            folder: folder.to_path_buf(),
            opened: SystemTime::now(),
            state: Mutex::new(State {
                backlog: Backlog::default(),
                scan: Scan::default(),
                order: Order::default(),
                size,
                about: 0,
                ended: None,
            }),
            news: watch::channel((0, 0)).0,
            typed: Mutex::new(None),
            hold: Mutex::new(None),
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    pub fn view(&self) -> View {
        let busy = lock(&self.hold).as_ref().and_then(|hold| hold.busy());
        self.view_of(&lock(&self.state), busy)
    }

    fn view_of(&self, state: &State, busy: Option<bool>) -> View {
        let since = self.opened.duration_since(SystemTime::UNIX_EPOCH);
        View {
            id: self.id.clone(),
            title: state.scan.title.clone().unwrap_or(self.shell.clone()),
            shell: self.shell.clone(),
            folder: crate::paths::show(&self.folder),
            opened_ms: since.map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(0)),
            size: state.size,
            ended: state.ended.map(|(code, _)| code),
            busy: if state.ended.is_some() {
                Some(false)
            } else {
                busy
            },
        }
    }

    /// Up to `most` bytes of what came after `from`.
    pub fn read(&self, from: Option<u64>, most: usize) -> Output {
        let state = lock(&self.state);
        let piece = state.backlog.read(from, most);
        Output {
            afresh: piece.afresh,
            from: piece.from,
            next: piece.next,
            about: state.about,
            view: self.view_of(&state, None),
            bytes: piece.bytes,
        }
    }

    /// Returns once there is more than a console has that read up to `from`
    /// and knows `about`, or after `wait`.
    pub async fn news(&self, from: Option<u64>, about: Option<u64>, wait: Duration) {
        let mut news = self.news.subscribe();
        let new =
            news.wait_for(|(end, now)| from != Some(*end) || about.is_some_and(|a| a != *now));
        // The channel lives as long as this terminal does.
        let _ = tokio::time::timeout(wait, new).await;
    }

    /// Types `bytes`, once every part of this writer before it was typed.
    pub fn write(&self, writer: &str, number: u64, bytes: Vec<u8>) -> Result<(), TerminalError> {
        let mut state = lock(&self.state);
        if state.ended.is_some() {
            return Err(TerminalError::Gone);
        }
        let ready = state.order.take(writer, number, bytes);
        // Sent on under the lock, so two calls cannot swap their parts.
        let typed = lock(&self.typed);
        let typed = typed.as_ref().ok_or(TerminalError::Gone)?;
        for bytes in ready {
            typed.send(bytes).map_err(|_| TerminalError::Gone)?;
        }
        Ok(())
    }

    /// The number of the part this writer is to send next.
    pub fn expects(&self, writer: &str) -> u64 {
        lock(&self.state).order.next(writer)
    }

    /// Answers with the `about` from which the size holds.
    pub fn resize(&self, size: Size) -> u64 {
        let size = Size::sane(size.cols, size.rows);
        let about = {
            let mut state = lock(&self.state);
            if state.size == size || state.ended.is_some() {
                return state.about;
            }
            state.size = size;
            state.about += 1;
            self.tell(&state);
            state.about
        };
        if let Some(hold) = lock(&self.hold).as_ref() {
            hold.resize(size);
        }
        about
    }

    fn tell(&self, state: &State) {
        self.news.send_replace((state.backlog.end(), state.about));
    }

    fn wrote(&self, bytes: &[u8]) {
        let mut state = lock(&self.state);
        let title = state.scan.title.clone();
        state.scan.read(bytes);
        state.backlog.push(bytes);
        if state.scan.title != title {
            state.about += 1;
        }
        self.tell(&state);
    }

    /// Its shell is over. What it wrote can still be read.
    fn is_over(&self, code: i64) {
        *lock(&self.typed) = None;
        let mut state = lock(&self.state);
        if state.ended.is_none() {
            state.ended = Some((code, Instant::now()));
            state.about += 1;
            self.tell(&state);
        }
    }

    fn end(&self) {
        *lock(&self.typed) = None;
        let hold = lock(&self.hold).take();
        if let Some(mut hold) = hold {
            hold.end();
        }
        self.is_over(-1);
    }
}

/// Every terminal of this computer. Cheap to clone.
#[derive(Clone, Default)]
pub struct Terminals {
    open: Arc<Mutex<HashMap<String, Arc<Terminal>>>>,
}

impl Terminals {
    /// Starts a shell in `folder`, a whole path or one from `~`. Waits for the system, so not on an async
    /// thread.
    pub fn open(
        &self,
        folder: &str,
        shell: Option<&str>,
        size: Size,
    ) -> Result<Arc<Terminal>, TerminalError> {
        let missing = || TerminalError::NoFolder(folder.to_owned());
        let home = crate::paths::home_dir().ok_or_else(missing)?;
        let folder = crate::paths::resolve(folder, &home).map_err(|_| missing())?;
        if !folder.is_dir() {
            return Err(TerminalError::NoFolder(crate::paths::show(&folder)));
        }
        let mut known = shells().into_iter();
        let shell = match shell {
            Some(id) => known.find(|choice| choice.id == id),
            None => known.next(),
        };
        let shell = shell.ok_or(TerminalError::NoShell)?;
        self.forget_ended();
        if lock(&self.open).len() >= MOST {
            return Err(TerminalError::TooMany);
        }
        let terminal = open::open(&shell, &folder, Size::sane(size.cols, size.rows))?;
        lock(&self.open).insert(terminal.id.clone(), Arc::clone(&terminal));
        Ok(terminal)
    }

    pub fn get(&self, id: &str) -> Result<Arc<Terminal>, TerminalError> {
        lock(&self.open).get(id).cloned().ok_or(TerminalError::Gone)
    }

    /// Oldest first.
    pub fn list(&self) -> Vec<View> {
        self.forget_ended();
        let open: Vec<_> = lock(&self.open).values().cloned().collect();
        let mut views: Vec<_> = open.iter().map(|terminal| terminal.view()).collect();
        views.sort_by(|a, b| (a.opened_ms, &a.id).cmp(&(b.opened_ms, &b.id)));
        views
    }

    /// Ends a shell and everything in it. Waits for the system.
    pub fn close(&self, id: &str) -> Result<Arc<Terminal>, TerminalError> {
        let closed = lock(&self.open).remove(id).ok_or(TerminalError::Gone)?;
        closed.end();
        Ok(closed)
    }

    /// Ends all of them, as when RMA stops.
    pub fn close_all(&self) {
        let all: Vec<_> = lock(&self.open).drain().collect();
        for (_, terminal) in all {
            terminal.end();
        }
    }

    fn forget_ended(&self) {
        lock(&self.open).retain(|_, terminal| {
            lock(&terminal.state)
                .ended
                .is_none_or(|(_, at)| at.elapsed() < KEEP_ENDED)
        });
    }
}

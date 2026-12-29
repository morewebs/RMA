//! A shell on a screen of the system: a pty, or ConPTY on Windows.

use std::io::{Read, Write};
use std::path::Path;
use std::sync::{Arc, mpsc};
use std::time::Duration;

use portable_pty::{ChildKiller, MasterPty, PtySize, native_pty_system};

use super::start::{ShellChoice, command};
use super::{Hold, Size, Terminal, TerminalError, lock};

/// What a shell wrote just before it ended is still on its way for a moment.
const LAST_WORDS: Duration = Duration::from_millis(250);

struct Pty {
    master: Box<dyn MasterPty + Send>,
    killer: Box<dyn ChildKiller + Send + Sync>,
    #[cfg(unix)]
    shell: Option<u32>,
}

fn pty_size(size: Size) -> PtySize {
    PtySize {
        rows: size.rows,
        cols: size.cols,
        pixel_width: 0,
        pixel_height: 0,
    }
}

impl Hold for Pty {
    fn resize(&self, size: Size) {
        let _ = self.master.resize(pty_size(size));
    }

    /// The shell hands its screen to what it runs, and takes it back after.
    #[cfg(unix)]
    fn busy(&self) -> Option<bool> {
        let shell = i64::from(self.shell?);
        let front = self.master.process_group_leader()?;
        Some(i64::from(front) != shell)
    }

    #[cfg(windows)]
    fn busy(&self) -> Option<bool> {
        None
    }

    fn end(&mut self) {
        let _ = self.killer.kill();
    }
}

fn failed(error: impl std::fmt::Display) -> TerminalError {
    TerminalError::Failed(error.to_string())
}

pub(super) fn open(
    shell: &ShellChoice,
    folder: &Path,
    size: Size,
) -> Result<Arc<Terminal>, TerminalError> {
    let pair = native_pty_system()
        .openpty(pty_size(size))
        .map_err(failed)?;
    let mut output = pair.master.try_clone_reader().map_err(failed)?;
    let mut input = pair.master.take_writer().map_err(failed)?;
    let mut child = pair
        .slave
        .spawn_command(command(shell, folder))
        .map_err(failed)?;
    // Held here, it would keep the screen open after the shell is gone.
    drop(pair.slave);

    let terminal = Arc::new(Terminal::new(shell.name.clone(), folder, size));
    *lock(&terminal.hold) = Some(Box::new(Pty {
        master: pair.master,
        killer: child.clone_killer(),
        #[cfg(unix)]
        shell: child.process_id(),
    }));

    // A program that does not read what is typed must hold up nothing else.
    let (typed, waiting) = mpsc::channel::<Vec<u8>>();
    *lock(&terminal.typed) = Some(typed);
    thread("terminal-in", move || {
        for bytes in waiting {
            if input
                .write_all(&bytes)
                .and_then(|()| input.flush())
                .is_err()
            {
                break;
            }
        }
    })?;

    let (done, all_read) = mpsc::channel::<()>();
    let reads = Arc::clone(&terminal);
    thread("terminal-out", move || {
        let mut buffer = [0u8; 16 * 1024];
        let mut start = cfg!(windows);
        loop {
            match output.read(&mut buffer) {
                Ok(0) => break,
                Ok(count) if start => {
                    start = false;
                    begin(&reads, &buffer[..count]);
                }
                Ok(count) => reads.wrote(&buffer[..count]),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        let _ = done.send(());
    })?;

    let waits = Arc::clone(&terminal);
    thread("terminal-end", move || {
        let code = child
            .wait()
            .map_or(-1, |status| i64::from(status.exit_code()));
        // On Windows the output only ends once the screen is taken away, and
        // on Unix a program left behind may hold it open.
        let _ = all_read.recv_timeout(LAST_WORDS);
        drop(lock(&waits.hold).take());
        let _ = all_read.recv_timeout(LAST_WORDS);
        waits.is_over(code);
    })?;
    Ok(terminal)
}

/// Windows asks where the cursor is before it draws anything, and holds the
/// shell until it hears. Nobody may be looking yet, and it is a new screen.
fn begin(terminal: &Terminal, bytes: &[u8]) {
    const WHERE: &[u8] = b"\x1b[6n";
    let Some(at) = bytes.windows(WHERE.len()).position(|part| part == WHERE) else {
        return terminal.wrote(bytes);
    };
    if let Some(typed) = lock(&terminal.typed).as_ref() {
        let _ = typed.send(b"\x1b[1;1R".to_vec());
    }
    terminal.wrote(&bytes[..at]);
    terminal.wrote(&bytes[at + WHERE.len()..]);
}

fn thread(name: &str, work: impl FnOnce() + Send + 'static) -> Result<(), TerminalError> {
    std::thread::Builder::new()
        .name(name.into())
        .spawn(work)
        .map(drop)
        .map_err(failed)
}

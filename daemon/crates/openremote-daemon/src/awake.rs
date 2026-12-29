//! Keeps the computer from going to sleep by itself while a chat works.
//!
//! A long turn on a laptop outlasts the time the system waits for its user,
//! and an App that is put to sleep stops half way: the chat looks as if it did
//! part of the work. A chat handed to a teammate holds the computer up too: its
//! owner has walked away, and the teammate may write at any time. Only sleep for want of input is held off. The screen may
//! go dark, and closing the lid or choosing Sleep does what it always does.

use std::sync::Weak;
use std::time::Duration;

use crate::app::App;

/// Far shorter than any system's wait for its user.
const LOOK_EVERY: Duration = Duration::from_secs(15);

pub(crate) fn start(app: Weak<App>) {
    tokio::spawn(async move {
        let mut hold = None;
        let mut clock = tokio::time::interval(LOOK_EVERY);
        clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            clock.tick().await;
            let Some(app) = app.upgrade() else {
                return;
            };
            let needed = app.shared_chats.handed_over(app.cloud.device_id())
                || app.supervisor.works_here().await;
            match (needed, hold.is_some()) {
                (true, false) => hold = system::Hold::take(),
                (false, true) => hold = None,
                _ => {}
            }
        }
    });
}

#[cfg(windows)]
mod system {
    use std::sync::mpsc;
    use windows_sys::Win32::System::Power::{
        ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
    };

    /// Windows ties the wish to the thread that makes it, so it gets one of
    /// its own, which ends when this is dropped.
    pub(super) struct Hold {
        _until_dropped: mpsc::Sender<()>,
    }

    impl Hold {
        pub(super) fn take() -> Option<Self> {
            let (tx, rx) = mpsc::channel::<()>();
            std::thread::Builder::new()
                .name("keep-awake".into())
                .spawn(move || {
                    // SAFETY: takes flags alone, and speaks for this thread.
                    #[allow(unsafe_code)]
                    unsafe {
                        SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED);
                    }
                    let _ = rx.recv();
                    // SAFETY: as above.
                    #[allow(unsafe_code)]
                    unsafe {
                        SetThreadExecutionState(ES_CONTINUOUS);
                    }
                })
                .ok()?;
            Some(Self { _until_dropped: tx })
        }
    }
}

#[cfg(not(windows))]
mod system {
    use std::process::Stdio;

    /// The system's own helper, for as long as it runs. It ends with this
    /// process too, however that ends.
    pub(super) struct Hold {
        _helper: tokio::process::Child,
    }

    impl Hold {
        /// Nothing where the system has no such helper, as in a container.
        pub(super) fn take() -> Option<Self> {
            let daemon = std::process::id().to_string();
            let helper = if cfg!(target_os = "macos") {
                let mut helper = tokio::process::Command::new("caffeinate");
                helper.args(["-i", "-w", &daemon]);
                helper
            } else {
                let mut helper = tokio::process::Command::new("systemd-inhibit");
                helper.args(["--what=idle", "--who=RMA", "--why=A chat is working"]);
                helper.args(["tail", "-f", "/dev/null", "--pid", &daemon]);
                helper
            }
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .ok()?;
            Some(Self { _helper: helper })
        }
    }
}

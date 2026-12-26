//! Which program has another App's chat open now.
//!
//! Only evidence counts: Claude Code lists its live sessions by process, and
//! Codex keeps the log or its writer lock open while it writes a chat. A file
//! that is merely there proves nothing, and neither does silence.
use serde_json::Value;
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Process {
    pub parent: u32,
    pub name: String,
}

pub(super) type Processes = BTreeMap<u32, Process>;

/// How much later than its own entry a process may seem to have begun, in
/// milliseconds. Outside Windows its age is known in whole seconds.
const LATE: u64 = if cfg!(windows) { 2_000 } else { 10_000 };

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Holder {
    /// Where it is open, as it reads after "Open in".
    pub place: String,
    pub busy: Option<bool>,
}

/// The process and those that started it, nearest first.
fn line_of(table: &Processes, pid: u32) -> Vec<(u32, &Process)> {
    let mut line = Vec::new();
    let mut next = pid;
    while let Some(process) = table.get(&next) {
        // A parent that is gone may have left its number to a later process.
        if line.len() > 32 || line.iter().any(|(seen, _)| *seen == next) {
            break;
        }
        line.push((next, process));
        next = process.parent;
    }
    line
}

fn ours(table: &Processes, me: u32, pid: u32) -> bool {
    line_of(table, pid).iter().any(|(pid, _)| *pid == me)
}

fn place(table: &Processes, pid: u32, otherwise: &str) -> String {
    for (_, process) in line_of(table, pid) {
        let name = process.name.to_lowercase();
        let name = name.trim_end_matches(".exe");
        let found = match name {
            _ if name.starts_with("chatgpt") => "the ChatGPT app",
            _ if name.starts_with("openremote") || name == "rma" => "another RMA",
            "code" | "code - insiders" | "code helper (plugin)" => "VS Code",
            "cursor" => "Cursor",
            "windowsterminal" | "powershell" | "pwsh" | "cmd" | "bash" | "zsh" | "fish"
            | "tmux" => "a terminal",
            _ => continue,
        };
        return found.into();
    }
    otherwise.into()
}

/// Whether Claude Code's list names this session at all, alive or not.
pub(super) fn claude_lists(home: &Path, session: &str) -> bool {
    std::fs::read_dir(home.join("sessions")).is_ok_and(|folder| {
        folder.flatten().any(|file| {
            let path = file.path();
            path.extension().is_some_and(|kind| kind == "json")
                && std::fs::read_to_string(&path).is_ok_and(|row| row.contains(session))
        })
    })
}

/// Claude Code's own list: one file for each live process, named by its id.
/// `started` says when a process began, where the system tells.
pub(super) fn claude(
    home: &Path,
    session: &str,
    table: &Processes,
    me: u32,
    started: impl Fn(u32) -> Option<u64>,
) -> io::Result<Option<Holder>> {
    let folder = match std::fs::read_dir(home.join("sessions")) {
        Ok(folder) => folder,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err),
    };
    for file in folder.flatten() {
        let path = file.path();
        // The keys beside these files are never opened.
        if path.extension().is_none_or(|kind| kind != "json") {
            continue;
        }
        let Some(row) = std::fs::read(&path)
            .ok()
            .and_then(|raw| serde_json::from_slice::<Value>(&raw).ok())
        else {
            continue;
        };
        if row["sessionId"].as_str() != Some(session) {
            continue;
        }
        let Some(pid) = row["pid"].as_u64().and_then(|pid| u32::try_from(pid).ok()) else {
            continue;
        };
        if !table.contains_key(&pid) || ours(table, me, pid) {
            continue;
        }
        // Another program got the number of one that is gone.
        let reused = match (started(pid), row["startedAt"].as_u64()) {
            (Some(began), Some(listed)) => began > listed + LATE,
            _ => false,
        };
        if reused {
            continue;
        }
        let place = match row["entrypoint"].as_str() {
            Some("claude-vscode") => "VS Code".into(),
            Some("claude-desktop") => "the Claude app".into(),
            Some("openremote-rs") => "another RMA".into(),
            Some("cli") => "a terminal".into(),
            _ => place(table, pid, "Claude Code"),
        };
        return Ok(Some(Holder {
            place,
            busy: row["status"].as_str().map(|status| status == "busy"),
        }));
    }
    Ok(None)
}

/// Codex, from the processes that have its files open.
pub(super) fn codex(pids: &[u32], table: &Processes, me: u32) -> Option<Holder> {
    pids.iter()
        .filter(|pid| !ours(table, me, **pid))
        .find(|pid| {
            // A backup or a virus scan reads logs too.
            table.get(pid).is_some_and(|process| {
                let name = process.name.to_lowercase();
                name.contains("codex") || name.contains("chatgpt")
            })
        })
        .map(|pid| Holder {
            place: place(table, *pid, "Codex"),
            busy: None,
        })
}

/// The files Codex holds while it writes this chat.
pub(super) fn codex_files(home: &Path, thread: &str, log: Option<&Path>) -> Vec<PathBuf> {
    let lock = home
        .join("thread-writer-locks")
        .join(format!("{thread}.lock"));
    log.map(Path::to_path_buf)
        .into_iter()
        .chain([lock])
        .filter(|path| path.is_file())
        .collect()
}

#[cfg(unix)]
pub(super) fn processes() -> io::Result<Processes> {
    let out = std::process::Command::new("ps")
        .args(["-axo", "pid=,ppid=,comm="])
        .output()?;
    if !out.status.success() {
        return Err(io::ErrorKind::Unsupported.into());
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| {
            let (pid, rest) = line.trim_start().split_once(' ')?;
            let (parent, name) = rest.trim_start().split_once(' ')?;
            let name = name.trim().rsplit('/').next()?;
            Some((
                pid.parse().ok()?,
                Process {
                    parent: parent.parse().ok()?,
                    name: name.to_owned(),
                },
            ))
        })
        .collect())
}

/// When a process began, in milliseconds since 1970.
#[cfg(unix)]
pub(super) fn started(pid: u32) -> Option<u64> {
    let out = std::process::Command::new("ps")
        .args(["-o", "etime=", "-p", &pid.to_string()])
        .output()
        .ok()?;
    let now = u64::try_from(openremote_core::now_ms()).ok()?;
    now.checked_sub(age(&String::from_utf8_lossy(&out.stdout))? * 1_000)
}

/// The seconds in the `[[days-]hours:]minutes:seconds` that `ps` writes.
#[cfg(any(unix, test))]
fn age(etime: &str) -> Option<u64> {
    let (days, clock) = match etime.trim().split_once('-') {
        Some((days, clock)) => (days.parse::<u64>().ok()?, clock),
        None => (0, etime.trim()),
    };
    let clock = clock.split(':').try_fold(0, |total, part| {
        Some(total * 60 + part.parse::<u64>().ok()?)
    })?;
    Some(days * 86_400 + clock)
}

#[cfg(target_os = "linux")]
pub(super) fn having_open(files: &[PathBuf]) -> io::Result<Vec<u32>> {
    let files: Vec<_> = files.iter().filter_map(|f| f.canonicalize().ok()).collect();
    if files.is_empty() {
        return Ok(Vec::new());
    }
    let mut pids = Vec::new();
    for process in std::fs::read_dir("/proc")?.flatten() {
        let Some(pid) = process.file_name().to_str().and_then(|n| n.parse().ok()) else {
            continue;
        };
        // Another user's process says nothing, and holds no log of ours.
        let Ok(open) = std::fs::read_dir(process.path().join("fd")) else {
            continue;
        };
        if open
            .flatten()
            .any(|fd| std::fs::read_link(fd.path()).is_ok_and(|to| files.contains(&to)))
        {
            pids.push(pid);
        }
    }
    Ok(pids)
}

#[cfg(all(unix, not(target_os = "linux")))]
pub(super) fn having_open(files: &[PathBuf]) -> io::Result<Vec<u32>> {
    if files.is_empty() {
        return Ok(Vec::new());
    }
    // It ends with 1 when nothing has them open.
    let out = std::process::Command::new("lsof")
        .args(["-t", "--"])
        .args(files)
        .output()?;
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| line.trim().parse().ok())
        .collect())
}

#[cfg(windows)]
pub(super) use windows::{having_open, processes, started};

#[cfg(windows)]
#[allow(unsafe_code)]
mod windows {
    use super::{Process, Processes};
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::path::PathBuf;
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_MORE_DATA, ERROR_SUCCESS, FILETIME, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::RestartManager::{
        CCH_RM_SESSION_KEY, RM_PROCESS_INFO, RmEndSession, RmGetList, RmRegisterResources,
        RmStartSession,
    };
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    pub fn processes() -> io::Result<Processes> {
        let mut table = Processes::new();
        // SAFETY: the snapshot is checked, read with an entry that carries
        // its size, and closed once.
        unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snapshot == INVALID_HANDLE_VALUE {
                return Err(io::Error::last_os_error());
            }
            let mut entry = PROCESSENTRY32W {
                dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            let mut more = Process32FirstW(snapshot, &mut entry) != 0;
            while more {
                let name = &entry.szExeFile;
                let end = name.iter().position(|c| *c == 0).unwrap_or(name.len());
                table.insert(
                    entry.th32ProcessID,
                    Process {
                        parent: entry.th32ParentProcessID,
                        name: String::from_utf16_lossy(&name[..end]),
                    },
                );
                more = Process32NextW(snapshot, &mut entry) != 0;
            }
            CloseHandle(snapshot);
        }
        Ok(table)
    }

    /// When a process began, in milliseconds since 1970.
    pub fn started(pid: u32) -> Option<u64> {
        const TO_1970: u64 = 11_644_473_600_000;
        let mut times = [FILETIME::default(); 4];
        let [start, end, kernel, user] = &mut times;
        // SAFETY: the handle is checked and closed; the times are owned here.
        let ok = unsafe {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if process.is_null() {
                return None;
            }
            let ok = GetProcessTimes(process, start, end, kernel, user);
            CloseHandle(process);
            ok
        };
        let ticks = (u64::from(times[0].dwHighDateTime) << 32) | u64::from(times[0].dwLowDateTime);
        (ok != 0).then(|| (ticks / 10_000).saturating_sub(TO_1970))
    }

    /// Asks the Restart Manager, which looks without opening or closing
    /// anything of the programs it finds.
    pub fn having_open(files: &[PathBuf]) -> io::Result<Vec<u32>> {
        if files.is_empty() {
            return Ok(Vec::new());
        }
        let names: Vec<Vec<u16>> = files
            .iter()
            .map(|file| {
                // It does not take the long form of a path.
                let name = file.to_string_lossy();
                let name = name.strip_prefix(r"\\?\").unwrap_or(&name);
                std::ffi::OsStr::new(name)
                    .encode_wide()
                    .chain([0])
                    .collect()
            })
            .collect();
        let pointers: Vec<_> = names.iter().map(|name| name.as_ptr()).collect();
        let failed = |code: u32| io::Error::from_raw_os_error(code as i32);
        let mut session = 0;
        let mut key = [0u16; CCH_RM_SESSION_KEY as usize + 1];
        // SAFETY: the key has the size the API asks for, the names outlive
        // the session, and the session is ended on every path after this.
        let code = unsafe { RmStartSession(&mut session, 0, key.as_mut_ptr()) };
        if code != ERROR_SUCCESS {
            return Err(failed(code));
        }
        let mut found = Vec::new();
        // SAFETY: as above; the list is as long as `count` says.
        let code = unsafe {
            let mut code = RmRegisterResources(
                session,
                pointers.len() as u32,
                pointers.as_ptr(),
                0,
                std::ptr::null(),
                0,
                std::ptr::null(),
            );
            let mut room = 8;
            while code == ERROR_SUCCESS {
                let mut list = vec![RM_PROCESS_INFO::default(); room];
                let (mut needed, mut count, mut reasons) = (0, room as u32, 0);
                code = RmGetList(
                    session,
                    &mut needed,
                    &mut count,
                    list.as_mut_ptr(),
                    &mut reasons,
                );
                if code == ERROR_MORE_DATA && room < 1024 {
                    room = needed as usize + 8;
                    code = ERROR_SUCCESS;
                    continue;
                }
                if code == ERROR_SUCCESS {
                    found = list
                        .iter()
                        .take(count as usize)
                        .map(|process| process.Process.dwProcessId)
                        .collect();
                }
                break;
            }
            RmEndSession(session);
            code
        };
        if code == ERROR_SUCCESS {
            Ok(found)
        } else {
            Err(failed(code))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn table(rows: &[(u32, u32, &str)]) -> Processes {
        rows.iter()
            .map(|(pid, parent, name)| {
                (
                    *pid,
                    Process {
                        parent: *parent,
                        name: (*name).into(),
                    },
                )
            })
            .collect()
    }

    fn list(home: &Path, pid: u32, session: &str, entry: &str, status: &str) {
        let folder = home.join("sessions");
        std::fs::create_dir_all(&folder).unwrap();
        let row = serde_json::json!({
            "pid": pid, "sessionId": session, "startedAt": 10_000,
            "entrypoint": entry, "status": status,
        });
        std::fs::write(folder.join(format!("{pid}.json")), row.to_string()).unwrap();
    }

    #[test]
    fn a_live_claude_process_holds_its_session() {
        let home = tempfile::tempdir().unwrap();
        let procs = table(&[(1, 0, "init"), (20, 1, "claude"), (21, 1, "claude")]);
        let look = |id: &str, began: u64| claude(home.path(), id, &procs, 99, |_| Some(began));
        assert_eq!(look("a", 9_000).unwrap(), None, "no list at all");
        list(home.path(), 20, "a", "claude-vscode", "busy");
        list(home.path(), 21, "b", "cli", "idle");
        list(home.path(), 22, "gone", "cli", "busy");
        assert_eq!(
            look("a", 9_000).unwrap(),
            Some(Holder {
                place: "VS Code".into(),
                busy: Some(true)
            })
        );
        assert_eq!(
            look("b", 9_000).unwrap(),
            Some(Holder {
                place: "a terminal".into(),
                busy: Some(false)
            })
        );
        assert_eq!(look("gone", 9_000).unwrap(), None, "its process ended");
        assert_eq!(look("a", 60_000).unwrap(), None, "the number was reused");
    }

    #[test]
    fn the_age_of_a_process_is_read_and_this_one_is_young() {
        assert_eq!(age("   00:07\n"), Some(7));
        assert_eq!(age("01:02:03"), Some(3_723));
        assert_eq!(age("2-00:00:01"), Some(172_801));
        assert_eq!(age(""), None);
        let now = u64::try_from(openremote_core::now_ms()).unwrap();
        let began = started(std::process::id()).expect("every system RMA runs on tells");
        assert!(began <= now + LATE && now - began.min(now) < 3_600_000);
    }

    #[test]
    fn what_rma_runs_itself_is_not_elsewhere() {
        let home = tempfile::tempdir().unwrap();
        list(home.path(), 20, "a", "openremote-rs", "idle");
        let procs = table(&[
            (5, 1, "openremote-daemon"),
            (19, 5, "cmd"),
            (20, 19, "claude"),
        ]);
        assert_eq!(claude(home.path(), "a", &procs, 5, |_| None).unwrap(), None);
        let other = claude(home.path(), "a", &procs, 6, |_| None).unwrap();
        assert_eq!(other.unwrap().place, "another RMA");
    }

    #[test]
    fn codex_is_named_by_the_program_around_it() {
        let procs = table(&[
            (2, 1, "ChatGPT.exe"),
            (3, 2, "codex.exe"),
            (4, 1, "WindowsTerminal.exe"),
            (5, 4, "pwsh.exe"),
            (6, 5, "codex.exe"),
            (7, 1, "backup.exe"),
            (8, 8, "codex.exe"),
        ]);
        let look = |pid: u32| codex(&[pid], &procs, 99).map(|holder| holder.place);
        assert_eq!(look(3).as_deref(), Some("the ChatGPT app"));
        assert_eq!(look(6).as_deref(), Some("a terminal"));
        assert_eq!(look(8).as_deref(), Some("Codex"));
        assert_eq!(look(7), None, "a program that only reads the file");
        assert_eq!(look(1000), None);
    }

    #[test]
    fn an_open_file_names_its_process_and_a_closed_one_nobody() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("thread.lock");
        let mut file = std::fs::File::create(&path).unwrap();
        file.write_all(b"x").unwrap();
        let me = std::process::id();
        let files = [path];
        let Ok(open) = having_open(&files) else {
            return; // This system has no way to ask.
        };
        assert!(open.contains(&me), "{open:?}");
        drop(file);
        assert!(!having_open(&files).unwrap().contains(&me));
        assert!(processes().unwrap().contains_key(&me));
    }
}

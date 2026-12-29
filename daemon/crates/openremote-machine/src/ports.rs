//! The ports programs on this computer listen on, for its owner's list of the
//! sites that run here.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
#[cfg(not(any(target_os = "linux", target_os = "android")))]
use std::process::Command;

use serde::Serialize;

/// One port that this computer itself can connect to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct OpenPort {
    pub port: u16,
    /// The program that listens, where this account may see it.
    pub program: Option<String>,
    /// The folder it was started in, or whose program it runs. None for one
    /// that belongs to no folder of its own, like a system service.
    pub folder: Option<PathBuf>,
}

/// Every one, lowest first. `own` is the asking program, which is left out.
/// Reads the system's tables, so it is not for an async thread.
pub fn open_ports(own: u32) -> Vec<OpenPort> {
    let home = crate::paths::home_dir();
    let mut found: BTreeMap<u16, OpenPort> = BTreeMap::new();
    for Listening { port, pid } in system::listening() {
        if pid == Some(own) {
            continue;
        }
        let known = pid.map(system::program).unwrap_or_default();
        let folder = known.folder.filter(|at| is_own(at, home.as_deref()));
        let seen = OpenPort {
            port,
            program: known.name,
            folder,
        };
        // One program often listens twice, for IPv4 and for IPv6.
        let better = |old: &OpenPort| {
            (seen.folder.is_some(), seen.program.is_some())
                > (old.folder.is_some(), old.program.is_some())
        };
        if found.get(&port).is_none_or(better) {
            found.insert(port, seen);
        }
    }
    found.into_values().collect()
}

/// A folder someone would call a project: not the root, a drive or home.
fn is_own(folder: &Path, home: Option<&Path>) -> bool {
    folder.parent().is_some() && home.is_none_or(|home| folder != home && !home.starts_with(folder))
}

struct Listening {
    port: u16,
    pid: Option<u32>,
}

#[derive(Default)]
struct Program {
    name: Option<String>,
    folder: Option<PathBuf>,
}

/// What a program said, or nothing when it could not start.
#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn said(command: &mut Command) -> String {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
        .stdin(std::process::Stdio::null())
        .output()
        .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
        .unwrap_or_default()
}

/// Whether this computer reaches a program that listens on `address` by its
/// own loopback address.
#[cfg_attr(target_os = "linux", allow(dead_code))]
fn on_loopback(address: &str) -> bool {
    matches!(
        address.trim_matches(['[', ']']),
        "*" | "0.0.0.0" | "::" | "127.0.0.1" | "::1"
    )
}

#[cfg(any(target_os = "linux", target_os = "android"))]
mod system {
    use std::collections::HashMap;
    use std::fs;

    use super::{Listening, Program};

    pub(super) fn listening() -> Vec<Listening> {
        let tables = ["/proc/net/tcp", "/proc/net/tcp6"];
        let sockets: Vec<(u16, u64)> = tables
            .iter()
            .filter_map(|table| fs::read_to_string(table).ok())
            .flat_map(|table| table.lines().filter_map(listener).collect::<Vec<_>>())
            .collect();
        let owners = owners();
        sockets
            .into_iter()
            .map(|(port, socket)| Listening {
                port,
                pid: owners.get(&socket).copied(),
            })
            .collect()
    }

    /// The port and the socket of a row that listens where loopback reaches.
    pub(super) fn listener(row: &str) -> Option<(u16, u64)> {
        const LISTEN: &str = "0A";
        let mut fields = row.split_whitespace();
        let (address, port) = fields.nth(1)?.split_once(':')?;
        let state = fields.nth(1)?;
        let socket = fields.nth(5)?.parse().ok()?;
        let any = address.bytes().all(|b| b == b'0');
        let four = address == "0100007F";
        let six = address == "00000000000000000000000001000000";
        (state == LISTEN && (any || four || six))
            .then(|| Some((u16::from_str_radix(port, 16).ok()?, socket)))
            .flatten()
    }

    /// Which program holds which socket, for the programs this account sees.
    fn owners() -> HashMap<u64, u32> {
        let mut owners = HashMap::new();
        for entry in fs::read_dir("/proc").into_iter().flatten().flatten() {
            let Some(pid) = entry.file_name().to_str().and_then(|n| n.parse().ok()) else {
                continue;
            };
            let open = fs::read_dir(entry.path().join("fd"));
            for file in open.into_iter().flatten().flatten() {
                let to = fs::read_link(file.path()).unwrap_or_default();
                let socket = to
                    .to_str()
                    .and_then(|to| to.strip_prefix("socket:[")?.strip_suffix(']'))
                    .and_then(|socket| socket.parse().ok());
                if let Some(socket) = socket {
                    owners.insert(socket, pid);
                }
            }
        }
        owners
    }

    pub(super) fn program(pid: u32) -> Program {
        let name = fs::read_to_string(format!("/proc/{pid}/comm")).ok();
        Program {
            name: name.map(|name| name.trim().to_string()),
            folder: fs::read_link(format!("/proc/{pid}/cwd")).ok(),
        }
    }
}

#[cfg(all(unix, not(any(target_os = "linux", target_os = "android"))))]
mod system {
    use super::{Command, Listening, Program, on_loopback, said};

    const LSOF: &str = "/usr/sbin/lsof";

    pub(super) fn listening() -> Vec<Listening> {
        let list = said(Command::new(LSOF).args(["-nP", "-iTCP", "-sTCP:LISTEN", "-Fpn"]));
        let mut pid = None;
        let mut found = Vec::new();
        for line in list.lines() {
            if let Some(id) = line.strip_prefix('p') {
                pid = id.parse().ok();
            } else if let Some((address, port)) =
                line.strip_prefix('n').and_then(|at| at.rsplit_once(':'))
            {
                if let (true, Ok(port)) = (on_loopback(address), port.parse()) {
                    found.push(Listening { port, pid });
                }
            }
        }
        found
    }

    pub(super) fn program(pid: u32) -> Program {
        let pid = pid.to_string();
        let about = said(Command::new(LSOF).args(["-a", "-p", &pid, "-d", "cwd", "-Fcn"]));
        let field = |mark: char| about.lines().find_map(|line| line.strip_prefix(mark));
        Program {
            name: field('c').map(str::to_string),
            folder: field('n').map(Into::into),
        }
    }
}

#[cfg(windows)]
mod system {
    use super::{Command, Listening, Program, on_loopback, said, script_folder};

    /// `netstat` names the states in the system's language, so a listener is
    /// told by its missing other end.
    pub(super) fn listening() -> Vec<Listening> {
        let list = said(Command::new("netstat").args(["-a", "-n", "-o"]));
        list.lines().filter_map(listener).collect()
    }

    fn listener(row: &str) -> Option<Listening> {
        let fields: Vec<&str> = row.split_whitespace().collect();
        let [kind, here, there, .., pid] = fields.as_slice() else {
            return None;
        };
        let (address, port) = here.rsplit_once(':')?;
        (*kind == "TCP" && matches!(*there, "0.0.0.0:0" | "[::]:0") && on_loopback(address)).then(
            || {
                Some(Listening {
                    port: port.parse().ok()?,
                    pid: Some(pid.parse().ok()?),
                })
            },
        )?
    }

    /// Windows does not say in which folder a program was started. A dev
    /// server's own command line names a script in the project instead.
    pub(super) fn program(pid: u32) -> Program {
        let Some(line) = super::command_line::of(pid) else {
            return Program::default();
        };
        let program = line.split('"').find(|part| !part.trim().is_empty());
        let program = program.map(|first| match line.starts_with('"') {
            true => first,
            false => first.split_whitespace().next().unwrap_or(first),
        });
        let name = program.and_then(|path| path.rsplit(['\\', '/']).next());
        Program {
            name: name.map(|name| {
                let end = name.len().saturating_sub(4);
                match name.get(end..) {
                    Some(ending) if ending.eq_ignore_ascii_case(".exe") => name[..end].to_string(),
                    _ => name.to_string(),
                }
            }),
            folder: script_folder(&line),
        }
    }
}

/// The project a command line runs something of: what comes before
/// `node_modules`, or a virtual environment's folder.
#[cfg_attr(not(windows), allow(dead_code))]
fn script_folder(line: &str) -> Option<PathBuf> {
    const INSIDE: [&str; 4] = ["node_modules", ".venv", "venv", "target"];
    let lower = line.to_ascii_lowercase();
    let end = INSIDE
        .iter()
        .filter_map(|name| {
            let at = lower.find(&format!("\\{name}\\"));
            at.or_else(|| lower.find(&format!("/{name}/")))
        })
        .min()?;
    let before = &line[..end];
    // The last whole path in front of it: from its drive letter on.
    let colon = before.rfind(":\\").or_else(|| before.rfind(":/"))?;
    let start = colon.checked_sub(1)?;
    before.get(start..).map(PathBuf::from)
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod command_line {
    use windows_sys::Wdk::System::Threading::{
        NtQueryInformationProcess, ProcessCommandLineInformation,
    };
    use windows_sys::Win32::Foundation::{CloseHandle, UNICODE_STRING};
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

    /// Longer than any command line Windows starts.
    const MOST: usize = 70_000;

    /// How a program of this account was started.
    pub(super) fn of(pid: u32) -> Option<String> {
        // `u64`s, so that the structure at its start is aligned.
        let mut answer = vec![0u64; MOST / 8];
        let mut wrote = 0u32;
        // SAFETY: the handle is closed below, and the buffer is as long as said.
        let status = unsafe {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if process.is_null() {
                return None;
            }
            let status = NtQueryInformationProcess(
                process,
                ProcessCommandLineInformation,
                answer.as_mut_ptr().cast(),
                MOST as u32,
                &mut wrote,
            );
            CloseHandle(process);
            status
        };
        if status < 0 {
            return None;
        }
        // SAFETY: on success the buffer starts with a UNICODE_STRING whose text
        // lies in the same buffer, which outlives this borrow.
        let text = unsafe {
            let said = &*answer.as_ptr().cast::<UNICODE_STRING>();
            if said.Buffer.is_null() {
                return None;
            }
            std::slice::from_raw_parts(said.Buffer, usize::from(said.Length) / 2)
        };
        Some(String::from_utf16_lossy(text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_port_opened_here_is_found_and_the_asking_program_can_be_left_out() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let has = |own| open_ports(own).iter().any(|open| open.port == port);
        assert!(has(0));
        assert!(!has(std::process::id()));
    }

    #[test]
    fn home_and_what_holds_it_are_nobodys_project() {
        let home = Path::new("/home/ada");
        for (folder, own) in [
            ("/", false),
            ("/home", false),
            ("/home/ada", false),
            ("/home/ada/shop", true),
            ("/srv/shop", true),
        ] {
            assert_eq!(is_own(Path::new(folder), Some(home)), own, "{folder}");
        }
    }

    #[test]
    fn a_command_line_names_the_project_of_its_script() {
        for (line, folder) in [
            (
                r#""C:\Program Files\nodejs\node.exe" "C:\Users\ada\my shop\node_modules\vite\bin\vite.js" --port 3000"#,
                Some(r"C:\Users\ada\my shop"),
            ),
            (
                r"D:\work\api\.venv\Scripts\python.exe -m uvicorn app:main",
                Some(r"D:\work\api"),
            ),
            (
                r"node C:/work/site/node_modules/.bin/next dev",
                Some("C:/work/site"),
            ),
            (r"C:\Windows\System32\svchost.exe -k netsvcs", None),
            ("node node_modules/vite/bin/vite.js", None),
        ] {
            assert_eq!(
                script_folder(line).as_deref(),
                folder.map(Path::new),
                "{line}"
            );
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn only_rows_that_listen_where_loopback_reaches_count() {
        let row = |local: &str, state: &str| {
            system::listener(&format!(
                "   0: {local} 00000000:0000 {state} 00000000:00000000 00:00000000 00000000  1000        0 41234 1 0"
            ))
        };
        assert_eq!(row("0100007F:0BB8", "0A"), Some((3000, 41234)));
        assert_eq!(row("00000000:0BB8", "0A"), Some((3000, 41234)));
        assert_eq!(row("0100007F:0BB8", "01"), None);
        assert_eq!(row("0101A8C0:0BB8", "0A"), None);
        assert_eq!(
            system::listener("  sl  local_address rem_address   st"),
            None
        );
    }
}

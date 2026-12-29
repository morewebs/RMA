//! What this computer says about itself: its system, its disk, whether it is
//! short of memory or processor, and what would take it offline.

use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

/// Asking the system starts programs, and the answers rarely change.
const RISKS_FOR: Duration = Duration::from_secs(10 * 60);

/// When it was looked at, how RMA was kept available then, and what was found.
type Risks = (Instant, &'static str, Vec<&'static str>);

#[derive(Default)]
pub(super) struct Facts {
    risks: Arc<Mutex<Option<Risks>>>,
}

impl Facts {
    pub(super) async fn read(&self, data_dir: &Path, keeps: &'static str) -> Value {
        let (data_dir, risks) = (data_dir.to_path_buf(), Arc::clone(&self.risks));
        let read = tokio::task::spawn_blocking(move || {
            let mut known = risks.lock().unwrap_or_else(|e| e.into_inner());
            let fresh = known
                .as_ref()
                .filter(|(at, of, _)| at.elapsed() < RISKS_FOR && *of == keeps);
            let risks = match fresh {
                Some((_, _, risks)) => risks.clone(),
                None => {
                    let risks = look_for_risks(keeps);
                    *known = Some((Instant::now(), keeps, risks.clone()));
                    risks
                }
            };
            drop(known);
            let disk = fs2::statvfs(&data_dir).ok();
            json!({
                "system_name": system_name(),
                "disk": disk.map(|at| json!({"free": at.available_space(), "total": at.total_space()})),
                "pressure": pressure(),
                "risks": risks,
            })
        });
        read.await.unwrap_or_else(|_| json!({"risks": []}))
    }
}

/// What a system's own program answers. They are quick, and one that is not
/// there says nothing.
fn ask(program: &str, args: &[&str]) -> Option<String> {
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(openremote_harness::creation_flags());
    }
    let said = command.output().ok()?;
    said.status
        .success()
        .then(|| String::from_utf8_lossy(&said.stdout).into_owned())
}

fn system_name() -> Option<&'static str> {
    static NAME: OnceLock<Option<String>> = OnceLock::new();
    NAME.get_or_init(|| match std::env::consts::OS {
        "linux" => linux_name(&std::fs::read_to_string("/etc/os-release").ok()?),
        "macos" => Some(format!(
            "macOS {}",
            ask("sw_vers", &["-productVersion"])?.trim()
        )),
        "windows" => {
            const KEY: &str = r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion";
            windows_name(&ask("reg", &["query", KEY])?)
        }
        _ => None,
    })
    .as_deref()
}

fn linux_name(os_release: &str) -> Option<String> {
    let said = |key: &str| {
        let value = os_release.lines().find_map(|line| line.strip_prefix(key))?;
        Some(value.trim().trim_matches(['"', '\'']).to_string()).filter(|value| !value.is_empty())
    };
    match (said("NAME="), said("VERSION_ID=")) {
        (Some(name), Some(version)) => Some(format!("{name} {version}")),
        (name, _) => said("PRETTY_NAME=").or(name),
    }
}

/// Windows 11 still calls itself Windows 10 in the registry; its build does not.
fn windows_name(registry: &str) -> Option<String> {
    let said = |key: &str| {
        registry.lines().find_map(|line| {
            let (name, value) = line.trim().split_once("REG_SZ")?;
            (name.trim() == key).then(|| value.trim().to_string())
        })
    };
    let name = said("ProductName")?;
    let build: u32 = said("CurrentBuild")
        .and_then(|build| build.parse().ok())
        .unwrap_or(0);
    Some(if build >= 22_000 {
        name.replacen("Windows 10", "Windows 11", 1)
    } else {
        name
    })
}

/// Whether the user's services go on after they log out.
pub(super) fn lingers() -> bool {
    if !cfg!(target_os = "linux") {
        return false;
    }
    static NAME: OnceLock<Option<String>> = OnceLock::new();
    NAME.get_or_init(|| ask("id", &["-un"]).map(|name| name.trim().to_string()))
        .as_deref()
        .is_some_and(|name| Path::new("/var/lib/systemd/linger").join(name).exists())
}

/// Only for a machine that has to stay online: one that runs RMA with its app
/// is used while somebody sits at it.
fn look_for_risks(keeps: &str) -> Vec<&'static str> {
    let mut risks = Vec::new();
    if keeps == "app" {
        return risks;
    }
    let sleeps = match std::env::consts::OS {
        "macos" => ask("pmset", &["-g", "custom"]).is_some_and(|said| mac_sleeps(&said)),
        "windows" => ask(
            "powercfg",
            &["/q", "SCHEME_CURRENT", "SUB_SLEEP", "STANDBYIDLE"],
        )
        .is_some_and(|said| windows_sleeps(&said)),
        _ => false,
    };
    if sleeps {
        risks.push("sleep");
    }
    if keeps == "login" {
        risks.push("login");
    }
    if cfg!(target_os = "macos")
        && ask("fdesetup", &["status"]).is_some_and(|said| said.contains("FileVault is On"))
    {
        risks.push("filevault");
    }
    risks
}

/// Whether a Mac on mains power goes to sleep when nobody uses it.
fn mac_sleeps(pmset: &str) -> bool {
    let mains = pmset
        .split_once("AC Power:")
        .map_or(pmset, |(_, mains)| mains);
    mains.lines().any(|line| {
        let mut words = line.split_whitespace();
        words.next() == Some("sleep") && words.next().is_some_and(|minutes| minutes != "0")
    })
}

/// The last two numbers are the seconds before sleep on mains and on battery,
/// in every language of Windows.
fn windows_sleeps(powercfg: &str) -> bool {
    let numbers: Vec<u64> = powercfg
        .lines()
        .filter_map(|line| u64::from_str_radix(line.trim().rsplit_once("0x")?.1, 16).ok())
        .collect();
    matches!(numbers[..], [.., mains, _battery] if mains > 0)
}

/// Named only when it is bad enough that chats suffer.
fn pressure() -> Option<&'static str> {
    if short_of_memory() {
        return Some("memory");
    }
    processor_full().then_some("processor")
}

#[cfg(target_os = "linux")]
fn short_of_memory() -> bool {
    std::fs::read_to_string("/proc/meminfo").is_ok_and(|said| linux_memory_short(&said))
}

#[cfg(any(target_os = "linux", test))]
fn linux_memory_short(meminfo: &str) -> bool {
    let said = |key: &str| -> Option<u64> {
        let line = meminfo.lines().find_map(|line| line.strip_prefix(key))?;
        line.split_whitespace().next()?.parse().ok()
    };
    match (said("MemAvailable:"), said("MemTotal:")) {
        (Some(free), Some(all)) => free * 100 < all * 5,
        _ => false,
    }
}

/// The Mac says itself when it is critical (4), which free memory does not.
#[cfg(target_os = "macos")]
fn short_of_memory() -> bool {
    ask("sysctl", &["-n", "kern.memorystatus_vm_pressure_level"])
        .is_some_and(|level| level.trim() == "4")
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn short_of_memory() -> bool {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut memory = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: the struct names its own size and outlives the call.
    unsafe { GlobalMemoryStatusEx(&mut memory) != 0 && memory.dwMemoryLoad >= 95 }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn short_of_memory() -> bool {
    false
}

/// Twice as much to do as there are processors, for five minutes.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[allow(unsafe_code)]
fn processor_full() -> bool {
    let mut load = [0f64; 3];
    // SAFETY: the array has room for the three numbers asked for.
    let got = unsafe { libc::getloadavg(load.as_mut_ptr(), 3) };
    let processors = std::thread::available_parallelism().map_or(1, usize::from);
    got == 3 && load[1] > 2.0 * processors as f64
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn processor_full() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn systems_have_the_name_people_use() {
        let ubuntu = "PRETTY_NAME=\"Ubuntu 24.04.3 LTS\"\nNAME=\"Ubuntu\"\nVERSION_ID=\"24.04\"\n";
        assert_eq!(linux_name(ubuntu).as_deref(), Some("Ubuntu 24.04"));
        let arch = "NAME=\"Arch Linux\"\nPRETTY_NAME=\"Arch Linux\"\n";
        assert_eq!(linux_name(arch).as_deref(), Some("Arch Linux"));
        assert_eq!(linux_name(""), None);

        let registry = |name: &str, build: &str| {
            format!(
                "\r\nHKEY_LOCAL_MACHINE\\...\r\n    CurrentBuild    REG_SZ    {build}\r\n    ProductName    REG_SZ    {name}\r\n"
            )
        };
        let named = |name, build| windows_name(&registry(name, build)).unwrap();
        assert_eq!(named("Windows 10 Pro", "26100"), "Windows 11 Pro");
        assert_eq!(named("Windows 10 Pro", "19045"), "Windows 10 Pro");
        assert_eq!(
            named("Windows Server 2025 Standard", "26100"),
            "Windows Server 2025 Standard"
        );
    }

    #[test]
    fn sleep_counts_on_mains_power() {
        let pmset = "Battery Power:\n sleep                1\n disksleep            10\nAC Power:\n displaysleep         10\n sleep                0\n";
        assert!(!mac_sleeps(pmset));
        assert!(mac_sleeps(
            &pmset.replace(" sleep                0", " sleep                15")
        ));

        let powercfg = |mains: &str| {
            format!(
                "    Mindestwert: 0x00000000\r\n    Index der Wechselstromeinstellung: {mains}\r\n    Index der Gleichstromeinstellung: 0x00000384\r\n\r\n"
            )
        };
        assert!(windows_sleeps(&powercfg("0x00000708")));
        assert!(!windows_sleeps(&powercfg("0x00000000")));
        assert!(!windows_sleeps(""));
    }

    #[test]
    fn memory_is_short_below_a_twentieth() {
        let said =
            |free: u32| format!("MemTotal:  16000000 kB\nMemFree: 1 kB\nMemAvailable: {free} kB\n");
        assert!(linux_memory_short(&said(700_000)));
        assert!(!linux_memory_short(&said(900_000)));
        assert!(!linux_memory_short("nothing"));
    }
}

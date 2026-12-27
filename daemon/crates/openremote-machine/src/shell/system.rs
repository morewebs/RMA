//! Facts about this computer that agents are told.

/// "Windows 11 (build 26100)", "macOS 15.2", "Ubuntu 24.04.1 LTS".
#[cfg(windows)]
pub(crate) fn name() -> String {
    use super::registry::{HKEY_LOCAL_MACHINE, text};
    let key = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    let build = text(HKEY_LOCAL_MACHINE, key, "CurrentBuildNumber")
        .and_then(|build| build.trim().parse::<u32>().ok());
    // Windows 11 still calls itself Windows 10 in the registry.
    match build {
        Some(build) if build >= 22_000 => format!("Windows 11 (build {build})"),
        Some(build) => format!("Windows 10 (build {build})"),
        None => "Windows".into(),
    }
}

/// Whether this Windows can run a program in process isolation, which Codex's
/// sandbox needs: 24H2 and 25H2 with the updates that brought it, and later.
#[cfg(windows)]
pub fn isolates_processes() -> bool {
    use super::registry::{HKEY_LOCAL_MACHINE, number, text};
    let key = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    let build = text(HKEY_LOCAL_MACHINE, key, "CurrentBuildNumber")
        .and_then(|build| build.trim().parse::<u32>().ok());
    let update = number(HKEY_LOCAL_MACHINE, key, "UBR");
    build
        .zip(update)
        .is_some_and(|(build, update)| new_enough(build, update))
}

/// Linux and Mac have had what it needs all along.
#[cfg(not(windows))]
pub fn isolates_processes() -> bool {
    cfg!(any(target_os = "linux", target_os = "macos"))
}

#[cfg(any(windows, test))]
fn new_enough(build: u32, update: u32) -> bool {
    match build {
        26_100 | 26_200 => update >= 9_278,
        _ => build > 26_200,
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn name() -> String {
    let file = "/System/Library/CoreServices/SystemVersion.plist";
    let text = std::fs::read_to_string(file).unwrap_or_default();
    let version = text
        .split_once("<key>ProductVersion</key>")
        .and_then(|(_, rest)| rest.split_once("<string>"))
        .and_then(|(_, rest)| rest.split_once("</string>"))
        .map_or("", |(version, _)| version.trim());
    format!("macOS {version}").trim_end().to_owned()
}

#[cfg(all(unix, not(target_os = "macos")))]
pub(crate) fn name() -> String {
    std::fs::read_to_string("/etc/os-release")
        .unwrap_or_default()
        .lines()
        .find_map(|line| line.strip_prefix("PRETTY_NAME="))
        .map_or_else(|| "Linux".into(), |name| name.trim_matches('"').to_owned())
}

/// Today where the user is, as 2026-01-31.
#[cfg(windows)]
#[allow(unsafe_code)]
pub(crate) fn today() -> String {
    use windows_sys::Win32::Globalization::GetDateFormatEx;
    let format: Vec<u16> = "yyyy-MM-dd\0".encode_utf16().collect();
    let empty = [0u16];
    let mut out = [0u16; 32];
    // SAFETY: the texts end in a zero and the buffer's real size is passed.
    // Without a date the call uses the local one.
    let written = unsafe {
        GetDateFormatEx(
            empty.as_ptr(),
            0,
            std::ptr::null(),
            format.as_ptr(),
            out.as_mut_ptr(),
            32,
            std::ptr::null(),
        )
    };
    let length = usize::try_from(written).unwrap_or(0).saturating_sub(1);
    String::from_utf16_lossy(&out[..length])
}

#[cfg(unix)]
#[allow(unsafe_code)]
pub(crate) fn today() -> String {
    // SAFETY: both structs are plain data owned by this function, for which
    // zero is a valid value.
    let day = unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut day: libc::tm = std::mem::zeroed();
        libc::localtime_r(&now, &mut day);
        day
    };
    format!(
        "{:04}-{:02}-{:02}",
        day.tm_year + 1900,
        day.tm_mon + 1,
        day.tm_mday
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn process_isolation_came_with_an_update() {
        for (build, update, able) in [
            (19_045, 9_999, false),
            (22_631, 9_999, false),
            (26_100, 9_277, false),
            (26_100, 9_278, true),
            (26_200, 9_278, true),
            (26_200, 1, false),
            (28_000, 1, true),
        ] {
            assert_eq!(super::new_enough(build, update), able, "{build}.{update}");
        }
    }
}

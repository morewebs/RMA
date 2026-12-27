//! Where Muse Code is installed.
//!
//! Meta's installer leaves a small launcher and, beside it, the program under
//! a name that carries its version (`muse-bin-1.5.5-R11585.1`). On Unix the
//! launcher is a shell script that becomes the program, so it is started as
//! it is. On Windows it is a `.cmd` file, which cannot be started as a
//! program: `.muse-version` names the active one, and that runs instead.
//! An update deletes older programs, so a path found once can be gone later
//! ([`current`] finds its successor).

use std::path::{Path, PathBuf};

use openremote_harness::Resolution;
use openremote_harness::paths::{first_file, home_dir, local_app_data, search_dirs, under, which};

const VERSION_FILE: &str = ".muse-version";
const RELEASE_FILE: &str = ".muse-release-info.json";
const PROGRAM: &str = "muse-bin-";

pub(crate) fn resolve_impl(override_path: Option<PathBuf>) -> Resolution {
    // An override is authoritative, as for every App.
    if let Some(path) = override_path {
        return if path.is_file() {
            Resolution::Executable(path)
        } else {
            Resolution::Unavailable
        };
    }
    let chosen = std::env::var_os("MUSE_INSTALL_DIR")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute());
    let found = if cfg!(windows) {
        let local = local_app_data().map(|dir| under(&dir, &["Programs", "muse"]));
        chosen
            .into_iter()
            .chain(local)
            .chain(search_dirs())
            .find_map(|dir| installed_program(&dir))
    } else {
        first_file(chosen.map(|dir| dir.join("muse")))
            .or_else(|| which("muse"))
            .or_else(|| first_file(home_dir().map(|home| under(&home, &[".local", "bin", "muse"]))))
    };
    found.map_or(Resolution::Unavailable, Resolution::Executable)
}

/// The program `.muse-version` of a Windows install names.
fn installed_program(dir: &Path) -> Option<PathBuf> {
    let program = dir.join(format!("{PROGRAM}{}.exe", active_version(dir)?));
    program.is_file().then_some(program)
}

fn active_version(dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(dir.join(VERSION_FILE)).ok()?;
    let version = text.trim().trim_start_matches('\u{feff}');
    is_version(version).then(|| version.to_string())
}

/// `1.5.5-R11585` or `1.5.5-R11585.1`. The text becomes part of a path, so
/// nothing else is taken.
fn is_version(text: &str) -> bool {
    let numbers = |text: &str, counts: &[usize]| {
        let parts: Vec<&str> = text.split('.').collect();
        counts.contains(&parts.len())
            && parts
                .iter()
                .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
    };
    text.split_once("-R")
        .is_some_and(|(version, build)| numbers(version, &[3]) && numbers(build, &[1, 2]))
}

/// The version a program of a Windows install has in its name.
fn version_in_name(program: &Path) -> Option<&str> {
    let version = program.file_stem()?.to_str()?.strip_prefix(PROGRAM)?;
    is_version(version).then_some(version)
}

/// This install's program now: the same path, or the one that replaced it in
/// an update.
pub fn current(program: &Path) -> PathBuf {
    if !program.is_file() && version_in_name(program).is_some() {
        if let Some(newer) = program.parent().and_then(installed_program) {
            return newer;
        }
    }
    program.to_path_buf()
}

/// The script that installs and updates: `muse` itself on Unix, and the
/// PowerShell launcher beside the program on Windows. `None` for a program
/// that did not come from Meta's installer.
pub fn launcher(program: &Path) -> Option<PathBuf> {
    if cfg!(windows) {
        version_in_name(program)?;
        first_file([program.parent()?.join(".muse-launcher.ps1")])
    } else {
        // The installer keeps the active version beside the launcher.
        let real = std::fs::canonicalize(program).ok()?;
        real.parent()?
            .join(VERSION_FILE)
            .is_file()
            .then(|| program.to_path_buf())
    }
}

/// What the launcher tells the program about its release. Only the notes of
/// the version that runs are handed on.
pub fn release_info(program: &Path) -> Option<String> {
    let version = version_in_name(program)?;
    let text = std::fs::read_to_string(program.parent()?.join(RELEASE_FILE)).ok()?;
    let text = text.trim().trim_start_matches('\u{feff}');
    let info: serde_json::Value = serde_json::from_str(text).ok()?;
    (info.get("version")?.as_str()? == version).then(|| text.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn install(version_file: &str, programs: &[&str]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(VERSION_FILE), version_file).unwrap();
        for version in programs {
            std::fs::write(dir.path().join(format!("muse-bin-{version}.exe")), "").unwrap();
        }
        dir
    }

    #[test]
    fn the_windows_install_is_the_versioned_program() {
        let dir = install("1.5.5-R11585.1\r\n", &["1.5.4-R11000", "1.5.5-R11585.1"]);
        assert_eq!(
            installed_program(dir.path()),
            Some(dir.path().join("muse-bin-1.5.5-R11585.1.exe"))
        );
    }

    #[test]
    fn a_version_file_that_is_not_a_version_finds_nothing() {
        for text in ["", "latest", "..\\evil", "1.5.5", "1.5-R1", "1.5.5-R1.2.3"] {
            let dir = install(text, &[]);
            assert_eq!(installed_program(dir.path()), None, "{text}");
        }
        // Named, but not there.
        assert_eq!(
            installed_program(install("1.5.5-R1", &[]).path()),
            None,
            "a version whose program is missing"
        );
    }

    #[test]
    fn a_replaced_program_is_found_again() {
        let dir = install("1.5.5-R2", &["1.5.5-R2"]);
        let old = dir.path().join("muse-bin-1.5.4-R1.exe");
        let new = dir.path().join("muse-bin-1.5.5-R2.exe");
        assert_eq!(current(&old), new);
        assert_eq!(current(&new), new);
        // Not from the installer: nothing takes its place.
        let own = dir.path().join("my-muse.exe");
        assert_eq!(current(&own), own);
    }

    #[test]
    fn release_info_is_handed_on_only_for_the_installed_version() {
        let dir = install("1.5.5-R2", &["1.5.5-R2"]);
        let program = dir.path().join("muse-bin-1.5.5-R2.exe");
        assert_eq!(release_info(&program), None);
        let info = r#"{"version":"1.5.5-R2","channel":"muse-stable"}"#;
        std::fs::write(dir.path().join(RELEASE_FILE), format!("\u{feff}{info}\n")).unwrap();
        assert_eq!(release_info(&program).as_deref(), Some(info));
        std::fs::write(dir.path().join(RELEASE_FILE), r#"{"version":"1.5.4-R1"}"#).unwrap();
        assert_eq!(release_info(&program), None);
    }
}

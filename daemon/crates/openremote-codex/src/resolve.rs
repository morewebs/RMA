//! Codex CLI resolution: PATH first, then the official installer's bin
//! directory (`~/.local/bin/codex`, `%LOCALAPPDATA%\Programs\OpenAI\Codex\bin`),
//! then the npm layout (`@openai/codex` ships `bin/codex.js`, a node
//! wrapper around the platform binary - verified locally: `node
//! bin/codex.js --version` → `codex-cli 0.148.0`). Last, on Windows, the
//! Codex that comes with the desktop app: the same program, on the same
//! `~/.codex` and so the same sign-in, for a user who never installed the CLI.

use std::path::{Path, PathBuf};

use openremote_harness::Resolution;
use openremote_harness::paths::{first_file, home_dir, local_app_data, npm_packages, under, which};

pub(crate) fn resolve_impl(override_path: Option<PathBuf>) -> Resolution {
    // An override is authoritative: an injected daemon never leaks to the
    // machine's real CLIs, and an install test can make this harness
    // appear by materializing exactly this path.
    if let Some(path) = override_path {
        if path.is_file() {
            return Resolution::Executable(path);
        }
        return Resolution::Unavailable;
    }
    let name = if cfg!(windows) { "codex.exe" } else { "codex" };
    if let Some(exe) = which(name) {
        return Resolution::Executable(exe);
    }
    if let Some(exe) = first_file(installer_candidates(
        cfg!(windows),
        home_dir().as_deref(),
        local_app_data().as_deref(),
    )) {
        return Resolution::Executable(exe);
    }
    // ChatGPT for Mac bundles the CLI without adding it to the shell's PATH.
    #[cfg(target_os = "macos")]
    {
        let bundled = Path::new("/Applications/ChatGPT.app/Contents/Resources/codex-cli/bin/codex");
        if bundled.is_file() {
            return Resolution::Executable(bundled.to_owned());
        }
    }
    if cfg!(windows) {
        // A global install: node_modules\@openai\codex\bin\codex.js
        for package in npm_packages("@openai/codex") {
            let script = under(&package, &["bin", "codex.js"]);
            if script.is_file() {
                if let Some(node) = which("node.exe").or_else(|| which("node")) {
                    return Resolution::NodeScript { node, script };
                }
            }
        }
    }
    #[cfg(windows)]
    {
        let packages = openremote_harness::store_package_dirs(DESKTOP_PACKAGE);
        // Windows may show a package's file and still refuse to open it.
        if let Some(exe) = desktop_candidates(&packages, local_app_data().as_deref())
            .into_iter()
            .find(|exe| std::fs::File::open(exe).is_ok())
        {
            return Resolution::Executable(exe);
        }
    }
    Resolution::Unavailable
}

/// The desktop app's package family in the Microsoft Store.
#[cfg(windows)]
const DESKTOP_PACKAGE: &str = "OpenAI.Codex_2p2nqsd0c76g0";

/// The `codex.exe` of the desktop app: the one in its package, which is always
/// the current one, then the copies some versions of the app make under local
/// app data (`OpenAI\Codex\bin\<hash>`), newest first. Old copies stay behind.
#[cfg(any(windows, test))]
fn desktop_candidates(packages: &[PathBuf], local: Option<&Path>) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = packages
        .iter()
        .map(|package| under(package, &["app", "resources", "codex.exe"]))
        .collect();
    let copies = local.and_then(|l| std::fs::read_dir(under(l, &["OpenAI", "Codex", "bin"])).ok());
    let mut copies: Vec<_> = copies
        .into_iter()
        .flatten()
        .flatten()
        // A copy still being made is in `.staging-<hash>-...`.
        .filter(|entry| !entry.file_name().to_string_lossy().starts_with('.'))
        .map(|entry| entry.path().join("codex.exe"))
        .filter_map(|exe| Some((std::fs::metadata(&exe).ok()?.modified().ok()?, exe)))
        .collect();
    copies.sort_by(|a, b| b.cmp(a));
    found.extend(copies.into_iter().map(|(_, exe)| exe));
    found
}

/// Whether this Codex belongs to the Windows desktop app, which replaces it
/// when the app itself is updated: `codex update` is not for that one.
pub fn from_desktop_app(program: &Path) -> bool {
    let program = program
        .to_string_lossy()
        .replace('/', "\\")
        .to_ascii_lowercase();
    program.contains(r"\windowsapps\openai.codex_")
        || (program.contains(r"\openai\codex\bin\")
            && !program.contains(r"\programs\openai\codex\bin\"))
}

/// Where the official installer leaves the visible `codex`: a symlink in
/// `~/.local/bin` on Unix, a junction-backed bin dir under local app data
/// on Windows. A GUI-launched daemon often lacks either on PATH.
fn installer_candidates(windows: bool, home: Option<&Path>, local: Option<&Path>) -> Vec<PathBuf> {
    if windows {
        local
            .map(|l| under(l, &["Programs", "OpenAI", "Codex", "bin", "codex.exe"]))
            .into_iter()
            .collect()
    } else {
        home.map(|h| under(h, &[".local", "bin", "codex"]))
            .into_iter()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_installer_roots_per_os() {
        let home = Path::new("home");
        let local = Path::new("local");
        assert_eq!(
            installer_candidates(false, Some(home), Some(local)),
            [under(home, &[".local", "bin", "codex"])]
        );
        assert_eq!(
            installer_candidates(true, Some(home), Some(local)),
            [under(
                local,
                &["Programs", "OpenAI", "Codex", "bin", "codex.exe"]
            )]
        );
    }

    #[test]
    fn the_desktop_app_offers_its_package_and_then_its_newest_copy() {
        let local = std::env::temp_dir().join(format!("or-codex-desktop-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&local);
        let bin = under(&local, &["OpenAI", "Codex", "bin"]);
        let now = std::time::SystemTime::now();
        for (name, age) in [
            ("aaaa", 10),
            ("bbbb", 5),
            ("cccc", 20),
            (".staging-dddd-x", 0),
        ] {
            std::fs::create_dir_all(bin.join(name)).unwrap();
            let exe = std::fs::File::create(bin.join(name).join("codex.exe")).unwrap();
            exe.set_modified(now - std::time::Duration::from_secs(age))
                .unwrap();
        }
        // A folder that holds another program is no Codex.
        std::fs::create_dir_all(bin.join("eeee")).unwrap();
        let package = PathBuf::from("package");
        let copy = |name: &str| bin.join(name).join("codex.exe");
        assert_eq!(
            desktop_candidates(std::slice::from_ref(&package), Some(&local)),
            [
                under(&package, &["app", "resources", "codex.exe"]),
                copy("bbbb"),
                copy("aaaa"),
                copy("cccc"),
            ]
        );
        assert!(desktop_candidates(&[], Some(&local.join("nothing"))).is_empty());
        std::fs::remove_dir_all(&local).unwrap();
    }

    #[test]
    fn the_desktop_apps_codex_is_told_from_an_installed_one() {
        for theirs in [
            r"C:\Program Files\WindowsApps\OpenAI.Codex_26.1218.6710.0_x64__2p2nqsd0c76g0\app\resources\codex.exe",
            r"C:\Users\x\AppData\Local\OpenAI\Codex\bin\c38161ad8494f88c\codex.exe",
        ] {
            assert!(from_desktop_app(Path::new(theirs)), "{theirs}");
        }
        for installed in [
            r"C:\Users\x\AppData\Local\Programs\OpenAI\Codex\bin\codex.exe",
            r"C:\Users\x\AppData\Roaming\npm\node_modules\@openai\codex\bin\codex.js",
            "/usr/bin/codex",
        ] {
            assert!(!from_desktop_app(Path::new(installed)), "{installed}");
        }
    }
}

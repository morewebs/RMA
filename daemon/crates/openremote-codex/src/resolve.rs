//! Which Codex to run: the one inside the ChatGPT desktop app first, which is
//! signed in with the app and updated by it. Without the app, the Codex CLI:
//! PATH, then the official installer's bin directory (`~/.local/bin/codex`,
//! `%LOCALAPPDATA%\Programs\OpenAI\Codex\bin`), then the npm layout
//! (`@openai/codex` ships `bin/codex.js`, a node wrapper around the platform
//! binary - verified locally: `node bin/codex.js --version` → `codex-cli
//! 0.148.0`). Both are the same program on the same `~/.codex`.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use openremote_harness::Resolution;
use openremote_harness::paths::{home_dir, local_app_data, npm_packages, under, which, which_all};

/// Programs the system would not start for RMA. Windows can let a user read
/// the Codex in the ChatGPT app's package and still deny running it, which
/// only trying shows.
static CANNOT_START: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

fn refused() -> MutexGuard<'static, Vec<PathBuf>> {
    CANNOT_START.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The system refused to start `program`: another Codex is used from now on.
pub fn cannot_start(program: &Path) {
    let mut refused = refused();
    if !refused.iter().any(|known| known == program) {
        refused.push(program.to_path_buf());
    }
}

/// The programs that were refused.
pub fn that_cannot_start() -> Vec<PathBuf> {
    refused().clone()
}

/// Give every refused program another chance.
pub fn try_all_again() {
    refused().clear();
}

/// The first of `candidates` that is a file and was not refused.
fn first_startable(candidates: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    let refused = that_cannot_start();
    candidates
        .into_iter()
        .find(|exe| exe.is_file() && !refused.contains(exe))
}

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
    if let Some(exe) = desktop_app() {
        return Resolution::Executable(exe);
    }
    let name = if cfg!(windows) { "codex.exe" } else { "codex" };
    if let Some(exe) = first_startable(which_all(name)) {
        return Resolution::Executable(exe);
    }
    if let Some(exe) = first_startable(installer_candidates(
        cfg!(windows),
        home_dir().as_deref(),
        local_app_data().as_deref(),
    )) {
        return Resolution::Executable(exe);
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
    // Copies an app that is gone may have left: old, but better than nothing.
    #[cfg(windows)]
    if let Some(exe) = first_readable(desktop_copies(local_app_data().as_deref())) {
        return Resolution::Executable(exe);
    }
    Resolution::Unavailable
}

/// The Codex of the ChatGPT desktop app, when that app is installed.
#[cfg(windows)]
fn desktop_app() -> Option<PathBuf> {
    let packages = openremote_harness::store_package_dirs(DESKTOP_PACKAGE);
    first_readable(desktop_candidates(&packages, local_app_data().as_deref()))
}

#[cfg(target_os = "macos")]
fn desktop_app() -> Option<PathBuf> {
    first_startable(mac_candidates(Path::new("/Applications/ChatGPT.app")))
}

#[cfg(not(any(windows, target_os = "macos")))]
fn desktop_app() -> Option<PathBuf> {
    None
}

/// Windows may show a package's file and still refuse to open it.
#[cfg(windows)]
fn first_readable(candidates: Vec<PathBuf>) -> Option<PathBuf> {
    first_startable(
        candidates
            .into_iter()
            .filter(|exe| std::fs::File::open(exe).is_ok()),
    )
}

/// The app's package family in the Microsoft Store.
#[cfg(windows)]
const DESKTOP_PACKAGE: &str = "OpenAI.Codex_2p2nqsd0c76g0";

/// Where ChatGPT for Mac has kept its Codex, the current layout first.
#[cfg(any(target_os = "macos", test))]
fn mac_candidates(app: &Path) -> Vec<PathBuf> {
    let codex = under(app, &["Contents", "Resources", "codex-cli"]);
    vec![
        under(&codex, &["CodexCLI.app", "Contents", "MacOS", "codex"]),
        under(&codex, &["bin", "codex"]),
    ]
}

/// The `codex.exe` of an installed app: the one in its package, which is
/// always the current one, then its copies. Nothing when there is no package:
/// copies outlive the app, and an old one must not win over a CLI.
#[cfg(any(windows, test))]
fn desktop_candidates(packages: &[PathBuf], local: Option<&Path>) -> Vec<PathBuf> {
    if packages.is_empty() {
        return Vec::new();
    }
    packages
        .iter()
        .map(|package| under(package, &["app", "resources", "codex.exe"]))
        .chain(desktop_copies(local))
        .collect()
}

/// The copies some versions of the app make under local app data
/// (`OpenAI\Codex\bin\<hash>`), newest first.
#[cfg(any(windows, test))]
fn desktop_copies(local: Option<&Path>) -> Vec<PathBuf> {
    let folders = local.and_then(|l| std::fs::read_dir(under(l, &["OpenAI", "Codex", "bin"])).ok());
    let mut copies: Vec<_> = folders
        .into_iter()
        .flatten()
        .flatten()
        // A copy still being made is in `.staging-<hash>-...`.
        .filter(|entry| !entry.file_name().to_string_lossy().starts_with('.'))
        .map(|entry| entry.path().join("codex.exe"))
        .filter_map(|exe| Some((std::fs::metadata(&exe).ok()?.modified().ok()?, exe)))
        .collect();
    copies.sort_by(|a, b| b.cmp(a));
    copies.into_iter().map(|(_, exe)| exe).collect()
}

/// Whether this Codex belongs to the ChatGPT desktop app, which replaces it
/// when the app itself is updated: `codex update` is not for that one.
pub fn from_desktop_app(program: &Path) -> bool {
    let program = program
        .to_string_lossy()
        .replace('/', "\\")
        .to_ascii_lowercase();
    program.contains(r"\windowsapps\openai.codex_")
        || program.contains(r"\chatgpt.app\contents\")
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
        // Copies without the app: after a CLI, so not among the app's own.
        assert!(desktop_candidates(&[], Some(&local)).is_empty());
        assert_eq!(
            desktop_copies(Some(&local)),
            [copy("bbbb"), copy("aaaa"), copy("cccc")]
        );
        assert!(desktop_copies(Some(&local.join("nothing"))).is_empty());
        std::fs::remove_dir_all(&local).unwrap();
    }

    #[test]
    fn a_codex_that_may_not_start_is_passed_over() {
        let dir = std::env::temp_dir().join(format!("or-codex-refused-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let [app, cli] = ["app", "cli"].map(|name| dir.join(name));
        for exe in [&app, &cli] {
            std::fs::write(exe, b"").unwrap();
        }
        let pick = || first_startable([dir.join("missing"), app.clone(), cli.clone()]);
        assert_eq!(pick().as_ref(), Some(&app));
        cannot_start(&app);
        cannot_start(&app);
        let known = that_cannot_start();
        assert_eq!(known.iter().filter(|exe| **exe == app).count(), 1);
        assert_eq!(pick().as_ref(), Some(&cli));
        cannot_start(&cli);
        assert_eq!(pick(), None);
        try_all_again();
        assert_eq!(pick().as_ref(), Some(&app));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn chatgpt_for_mac_is_looked_into_in_both_layouts() {
        let app = Path::new("ChatGPT.app");
        let codex = under(app, &["Contents", "Resources", "codex-cli"]);
        assert_eq!(
            mac_candidates(app),
            [
                under(&codex, &["CodexCLI.app", "Contents", "MacOS", "codex"]),
                under(&codex, &["bin", "codex"]),
            ]
        );
    }

    #[test]
    fn the_desktop_apps_codex_is_told_from_an_installed_one() {
        for theirs in [
            r"C:\Program Files\WindowsApps\OpenAI.Codex_26.1218.6710.0_x64__2p2nqsd0c76g0\app\resources\codex.exe",
            r"C:\Users\x\AppData\Local\OpenAI\Codex\bin\c38161ad8494f88c\codex.exe",
            "/Applications/ChatGPT.app/Contents/Resources/codex-cli/bin/codex",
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

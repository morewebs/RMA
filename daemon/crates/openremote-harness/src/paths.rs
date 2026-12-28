//! The filesystem lookups every resolver shares: where programs are
//! installed, the home directory, and Windows' local app data. Each harness
//! crate keeps its own list of where its owner's installer puts the CLI;
//! these are only the primitives that list is built from.
//!
//! PATH alone is not enough. A desktop app is started with the PATH of the
//! desktop, not of the user's terminal: on a Mac that is four system folders,
//! with no Homebrew, nvm or npm folder on it.

use std::env;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::RwLock;

/// Folders on the PATH of the user's own shell, once it has been asked.
static SHELL_DIRS: RwLock<Vec<PathBuf>> = RwLock::new(Vec::new());

/// Look in these too from now on. True when that adds a folder.
pub fn also_search(path: &OsStr) -> bool {
    let known = search_dirs();
    let new: Vec<PathBuf> = env::split_paths(path)
        .filter(|dir| dir.is_absolute() && !known.contains(dir))
        .collect();
    if new.is_empty() {
        return false;
    }
    let mut dirs = SHELL_DIRS
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    dirs.extend(new);
    true
}

/// Every folder programs are looked for in: PATH, then where the usual tools
/// install to, then what the user's shell has beyond both. Relative PATH
/// entries are skipped - they resolve against whatever directory the daemon
/// happens to run in, which is never where a harness lives.
pub fn search_dirs() -> Vec<PathBuf> {
    let path = env::var_os("PATH").unwrap_or_default();
    let shell = SHELL_DIRS
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    let mut dirs: Vec<PathBuf> = Vec::new();
    let usual = usual_dirs(&Machine::this()).into_iter();
    for dir in env::split_paths(&path)
        .filter(|dir| dir.is_absolute())
        .chain(usual.filter(|dir| dir.is_dir()))
        .chain(shell)
    {
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    dirs
}

/// [`search_dirs`] as a PATH, for the programs RMA starts: an App installed
/// with npm needs the `node` beside it. `None` when it cannot be written as
/// one.
pub fn search_path() -> Option<OsString> {
    env::join_paths(search_dirs()).ok()
}

/// The command that starts an App, with [`search_path`] as its PATH: an App
/// is started where it was found, however long ago RMA was. Set anything else
/// after it, and that wins.
pub fn app_command(program: impl AsRef<OsStr>) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(program);
    if let Some(path) = search_path() {
        command.env("PATH", path);
    }
    command
}

/// Every file named `name` in the folders programs are installed in.
pub fn which_all(name: &str) -> Vec<PathBuf> {
    search_dirs()
        .into_iter()
        .map(|dir| dir.join(name))
        .filter(|candidate| candidate.is_file())
        .collect()
}

/// The first file named `name` in the folders programs are installed in.
pub fn which(name: &str) -> Option<PathBuf> {
    search_dirs()
        .into_iter()
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.is_file())
}

/// Every folder a package of `name` (`@openai/codex`) may be installed in by a
/// Node package manager on Windows, those that exist. The commands they put on
/// PATH there are scripts for a shell, which cannot be started as a program:
/// what they run is found in the package instead.
pub fn npm_packages(name: &str) -> Vec<PathBuf> {
    npm_roots(&Machine::this(), &search_dirs(), name)
        .into_iter()
        .map(|root| under(&root, &name.split('/').collect::<Vec<_>>()))
        .filter(|package| package.is_dir())
        .collect()
}

/// What the lists below are made from, so that a test can name its own.
struct Machine {
    windows: bool,
    home: Option<PathBuf>,
    local: Option<PathBuf>,
    roaming: Option<PathBuf>,
}

impl Machine {
    fn this() -> Self {
        let absolute = |path: &PathBuf| path.is_absolute();
        Self {
            windows: cfg!(windows),
            home: home_dir().filter(absolute),
            local: local_app_data().filter(absolute),
            roaming: env::var_os("APPDATA").map(PathBuf::from).filter(absolute),
        }
    }
}

/// Where Homebrew, the Node version managers and package managers, and the
/// Apps' own installers put commands.
fn usual_dirs(machine: &Machine) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let named = |name: &str| env::var_os(name).map(PathBuf::from);
    let Some(home) = machine.home.as_deref() else {
        return dirs;
    };
    dirs.push(under(home, &[".local", "bin"]));
    dirs.push(under(home, &[".bun", "bin"]));
    if machine.windows {
        if let Some(local) = &machine.local {
            dirs.push(under(local, &["Volta", "bin"]));
            dirs.push(under(local, &["pnpm"]));
        }
        if let Some(roaming) = &machine.roaming {
            dirs.push(under(roaming, &["npm"]));
            dirs.push(under(roaming, &["fnm", "aliases", "default"]));
        }
        dirs.extend(npm_prefix(home));
        if let Some(files) = named("PROGRAMFILES") {
            dirs.push(files.join("nodejs"));
        }
        return dirs;
    }
    let volta = named("VOLTA_HOME").unwrap_or_else(|| home.join(".volta"));
    dirs.push(volta.join("bin"));
    dirs.extend(nvm_dirs(
        &named("NVM_DIR").unwrap_or_else(|| home.join(".nvm")),
    ));
    dirs.extend(npm_prefix(home).map(|prefix| prefix.join("bin")));
    for inside in [
        ".npm-global/bin",
        ".local/share/fnm/aliases/default/bin",
        "Library/Application Support/fnm/aliases/default/bin",
        ".fnm/aliases/default/bin",
        ".local/share/mise/shims",
        ".asdf/shims",
        "n/bin",
        ".local/share/pnpm",
        "Library/pnpm",
        ".yarn/bin",
        ".config/yarn/global/node_modules/.bin",
        ".cargo/bin",
        ".deno/bin",
        ".linuxbrew/bin",
    ] {
        dirs.push(under(home, &inside.split('/').collect::<Vec<_>>()));
    }
    for system in [
        "/opt/homebrew/bin",
        "/usr/local/bin",
        "/home/linuxbrew/.linuxbrew/bin",
        "/opt/local/bin",
        "/snap/bin",
    ] {
        dirs.push(PathBuf::from(system));
    }
    dirs
}

/// The `prefix` set in the user's `.npmrc`: where npm installs commands
/// instead of its own folder.
fn npm_prefix(home: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(home.join(".npmrc")).ok()?;
    let prefix = text.lines().find_map(|line| {
        let (key, value) = line.split_once('=')?;
        (key.trim() == "prefix").then(|| value.trim().trim_matches(['"', '\'']).to_string())
    })?;
    let prefix = match prefix
        .strip_prefix("~/")
        .or_else(|| prefix.strip_prefix("${HOME}/"))
    {
        Some(inside) => home.join(inside),
        None => PathBuf::from(prefix),
    };
    prefix.is_absolute().then_some(prefix)
}

/// The commands of each Node version nvm has, the user's default first and
/// then the newest.
fn nvm_dirs(nvm: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(under(nvm, &["versions", "node"])) else {
        return Vec::new();
    };
    let default = std::fs::read_to_string(under(nvm, &["alias", "default"])).unwrap_or_default();
    let default = default.trim().trim_start_matches('v').to_string();
    let mut versions: Vec<(bool, Vec<u32>, PathBuf)> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let number = name.strip_prefix('v')?.to_string();
            let parts: Vec<u32> = number.split('.').map_while(|p| p.parse().ok()).collect();
            // "22" is the default for v22.1.0, and not for v2.2.1.
            let chosen =
                !default.is_empty() && format!("{number}.").starts_with(&format!("{default}."));
            Some((chosen, parts, entry.path().join("bin")))
        })
        .collect();
    versions.sort_by(|a, b| (b.0, &b.1).cmp(&(a.0, &a.1)));
    versions.into_iter().map(|(_, _, bin)| bin).collect()
}

/// The `node_modules` folders of global installs on Windows. npm keeps one
/// beside its commands; the others keep theirs elsewhere.
fn npm_roots(machine: &Machine, dirs: &[PathBuf], package: &str) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = dirs.iter().map(|dir| dir.join("node_modules")).collect();
    if let Some(home) = &machine.home {
        roots.push(under(home, &[".bun", "install", "global", "node_modules"]));
    }
    if let Some(local) = &machine.local {
        roots.push(under(local, &["Yarn", "Data", "global", "node_modules"]));
        let volta = under(local, &["Volta", "tools", "image", "packages"]);
        roots.push(under(&volta, &package.split('/').collect::<Vec<_>>()).join("node_modules"));
        // One folder per layout version: `pnpm\global\5\node_modules`.
        let layouts = std::fs::read_dir(under(local, &["pnpm", "global"]));
        for layout in layouts.into_iter().flatten().flatten() {
            roots.push(layout.path().join("node_modules"));
        }
    }
    roots
}

/// The user's home: `USERPROFILE` on Windows, `HOME` elsewhere (either is
/// honored on both, the way the owners' installers read them).
pub fn home_dir() -> Option<PathBuf> {
    env::var_os("USERPROFILE")
        .or_else(|| env::var_os("HOME"))
        .map(PathBuf::from)
}

/// `%LOCALAPPDATA%` - where several owners' Windows installers land.
pub fn local_app_data() -> Option<PathBuf> {
    env::var_os("LOCALAPPDATA").map(PathBuf::from)
}

/// The first candidate that exists as a file.
pub fn first_file(candidates: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    candidates.into_iter().find(|candidate| candidate.is_file())
}

/// `base` joined with each path segment - keeps candidate lists readable
/// without hard-coding a separator.
pub fn under(base: &Path, segments: &[&str]) -> PathBuf {
    segments.iter().fold(base.to_path_buf(), |p, s| p.join(s))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a_folder() -> PathBuf {
        let dir = env::temp_dir().join(format!(
            "or-paths-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn nvm_versions_come_with_the_default_first_and_then_the_newest() {
        let nvm = a_folder();
        for version in ["v9.1.0", "v22.3.0", "v20.11.1", "system"] {
            std::fs::create_dir_all(under(&nvm, &["versions", "node", version])).unwrap();
        }
        let names = || -> Vec<String> {
            nvm_dirs(&nvm)
                .iter()
                .map(|bin| {
                    let version = bin.parent().and_then(Path::file_name).unwrap();
                    version.to_string_lossy().into_owned()
                })
                .collect()
        };
        assert_eq!(names(), ["v22.3.0", "v20.11.1", "v9.1.0"]);
        std::fs::create_dir_all(nvm.join("alias")).unwrap();
        std::fs::write(under(&nvm, &["alias", "default"]), "20\n").unwrap();
        assert_eq!(names(), ["v20.11.1", "v22.3.0", "v9.1.0"]);
        // One that names no version here changes nothing.
        std::fs::write(under(&nvm, &["alias", "default"]), "2\n").unwrap();
        assert_eq!(names(), ["v22.3.0", "v20.11.1", "v9.1.0"]);
        std::fs::remove_dir_all(nvm).unwrap();
    }

    #[test]
    fn the_folder_npm_was_told_to_use_is_read_from_its_settings() {
        let home = a_folder();
        assert_eq!(npm_prefix(&home), None);
        std::fs::write(
            home.join(".npmrc"),
            "registry=https://x\nprefix = ~/tools\n",
        )
        .unwrap();
        assert_eq!(npm_prefix(&home), Some(home.join("tools")));
        std::fs::write(home.join(".npmrc"), "prefix=not/absolute\n").unwrap();
        assert_eq!(npm_prefix(&home), None);
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_mac_started_from_its_dock_still_looks_where_tools_install() {
        let machine = Machine {
            windows: false,
            home: Some(PathBuf::from("/Users/someone")),
            local: None,
            roaming: None,
        };
        let dirs = usual_dirs(&machine);
        for wanted in [
            "/opt/homebrew/bin",
            "/usr/local/bin",
            "/Users/someone/.bun/bin",
            "/Users/someone/.local/bin",
            "/Users/someone/.npm-global/bin",
        ] {
            assert!(dirs.contains(&PathBuf::from(wanted)), "{wanted}: {dirs:?}");
        }
    }

    #[test]
    fn a_package_is_looked_for_where_each_package_manager_keeps_it() {
        let local = a_folder();
        std::fs::create_dir_all(under(&local, &["pnpm", "global", "5"])).unwrap();
        let machine = Machine {
            windows: true,
            home: Some(local.join("home")),
            local: Some(local.clone()),
            roaming: None,
        };
        let beside = local.join("nodejs");
        let roots = npm_roots(&machine, std::slice::from_ref(&beside), "@openai/codex");
        for wanted in [
            beside.join("node_modules"),
            under(&local, &["pnpm", "global", "5", "node_modules"]),
            under(
                &local,
                &[
                    "Volta",
                    "tools",
                    "image",
                    "packages",
                    "@openai",
                    "codex",
                    "node_modules",
                ],
            ),
            under(
                &local,
                &["home", ".bun", "install", "global", "node_modules"],
            ),
        ] {
            assert!(roots.contains(&wanted), "{wanted:?}: {roots:?}");
        }
        std::fs::remove_dir_all(local).unwrap();
    }

    #[test]
    fn first_file_skips_what_does_not_exist() {
        let exe = std::env::current_exe().unwrap();
        let missing = std::env::temp_dir().join("or-paths-no-such-file");
        assert_eq!(first_file([missing, exe.clone()]), Some(exe));
    }

    #[test]
    fn under_joins_segments_in_order() {
        let base = Path::new("root");
        assert_eq!(
            under(base, &[".grok", "bin", "grok"]),
            Path::new("root").join(".grok").join("bin").join("grok")
        );
    }
}

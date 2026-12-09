//! Kilo Code is a built-in App that speaks ACP over stdio.

use std::path::Path;

use openremote_acp::AcpHarnessConfig;
use openremote_harness::Resolution;
use openremote_harness::paths::{home_dir, under, which};

pub const ID: &str = "kilo";
pub const NAME: &str = "Kilo Code";

pub fn config() -> AcpHarnessConfig {
    AcpHarnessConfig {
        id: ID.into(),
        label: NAME.into(),
        command: "kilo".into(),
        args: vec!["acp".into()],
        env: Default::default(),
        icon: None,
    }
}

pub fn resolve(override_path: Option<&Path>) -> Resolution {
    if let Some(path) = override_path {
        return openremote_acp::resolve_command("kilo", Some(path));
    }

    let binary = if cfg!(windows) { "kilo.exe" } else { "kilo" };
    // The official Unix installer and RMA's Windows installer use this
    // location. Check it even when the running daemon has not inherited it.
    let installed = home_dir()
        .filter(|home| home.is_absolute())
        .map(|home| under(&home, &[".kilo", "bin", binary]))
        .filter(|path| path.is_file());
    if let Some(path) = which(binary).or(installed) {
        return Resolution::Executable(path);
    }

    #[cfg(windows)]
    if let Some(node) = which("node.exe") {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let default_prefix =
            std::env::var_os("APPDATA").map(|dir| std::path::PathBuf::from(dir).join("npm"));
        if let Some(script) = npm_launcher(std::env::split_paths(&path).chain(default_prefix)) {
            return Resolution::NodeScript { node, script };
        }
    }
    Resolution::Unavailable
}

#[cfg(any(windows, test))]
fn npm_launcher(
    prefixes: impl IntoIterator<Item = std::path::PathBuf>,
) -> Option<std::path::PathBuf> {
    // npm installs shell wrappers on Windows. Run Kilo's own Node launcher
    // directly so it can pick the right binary without starting a shell.
    prefixes
        .into_iter()
        .filter(|dir| dir.is_absolute())
        .map(|dir| under(&dir, &["node_modules", "@kilocode", "cli", "bin", "kilo"]))
        .find(|path| path.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_contract_matches_kilo_acp_and_overrides_are_authoritative() {
        let config = config();
        config.validate().unwrap();
        assert_eq!(config.command, "kilo");
        assert_eq!(config.args, ["acp"]);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("kilo");
        assert_eq!(resolve(Some(&path)), Resolution::Unavailable);
        std::fs::write(&path, "").unwrap();
        assert_eq!(resolve(Some(&path)), Resolution::Executable(path));
    }

    #[test]
    fn npm_launcher_uses_the_package_script_not_the_shell_shim() {
        let dir = tempfile::tempdir().unwrap();
        let prefix = dir.path().to_path_buf();
        std::fs::write(prefix.join("kilo.cmd"), "").unwrap();
        assert_eq!(npm_launcher([prefix.clone()]), None);
        let script = under(
            &prefix,
            &["node_modules", "@kilocode", "cli", "bin", "kilo"],
        );
        std::fs::create_dir_all(script.parent().unwrap()).unwrap();
        std::fs::write(&script, "").unwrap();
        assert_eq!(npm_launcher([prefix]), Some(script));
    }
}

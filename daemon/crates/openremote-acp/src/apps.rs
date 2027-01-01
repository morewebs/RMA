//! Apps that speak ACP directly. The command, not the display name, identifies
//! the program; arguments go to the child as separate words, never to a shell.

use std::path::Path;

use openremote_harness::Resolution;
use openremote_harness::paths::{home_dir, which};

use crate::AcpHarnessConfig;

pub struct App {
    pub id: &'static str,
    pub name: &'static str,
    pub command: &'static str,
    pub args: &'static [&'static str],
    pub npm: Option<&'static str>,
}

const fn app(
    id: &'static str,
    name: &'static str,
    command: &'static str,
    args: &'static [&'static str],
    npm: Option<&'static str>,
) -> App {
    App {
        id,
        name,
        command,
        args,
        npm,
    }
}

// Keep the IDs of the former Cursor and Copilot presets: chat history and
// added accounts are keyed by those IDs.
pub const APPS: &[App] = &[
    app(
        "gemini",
        "Gemini CLI",
        "gemini",
        &["--acp"],
        Some("@google/gemini-cli"),
    ),
    app(
        "auggie",
        "Auggie",
        "auggie",
        &["--acp"],
        Some("@augmentcode/auggie"),
    ),
    app(
        "qwen",
        "Qwen Code",
        "qwen",
        &["--acp"],
        Some("@qwen-code/qwen-code"),
    ),
    app("kimi", "Kimi Code", "kimi", &["acp"], None),
    app("kiro", "Kiro CLI", "kiro-cli", &["acp"], None),
    app("devin", "Devin CLI", "devin", &["acp"], None),
    app(
        "copilot",
        "GitHub Copilot",
        "copilot",
        &["--acp"],
        Some("@github/copilot"),
    ),
    app(
        "cursor-agent",
        "Cursor Agent",
        "cursor-agent",
        &["acp"],
        None,
    ),
    app("fx", "FX", "fx", &["acp"], None),
    app(
        "droid",
        "Factory Droid",
        "droid",
        &["exec", "--output-format", "acp"],
        None,
    ),
    app(
        "codebuddy",
        "CodeBuddy Code",
        "codebuddy",
        &["--acp"],
        Some("@tencent-ai/codebuddy-code"),
    ),
    app("goose", "Goose", "goose", &["acp"], None),
];

pub fn find(id: &str) -> Option<&'static App> {
    APPS.iter().find(|app| app.id == id)
}

impl App {
    pub fn config(&self) -> AcpHarnessConfig {
        AcpHarnessConfig {
            id: self.id.into(),
            label: self.name.into(),
            command: self.command.into(),
            args: self.args.iter().map(|arg| (*arg).into()).collect(),
            env: Default::default(),
            icon: Some(
                if self.id == "cursor-agent" {
                    "cursor"
                } else {
                    self.id
                }
                .into(),
            ),
        }
    }

    pub fn resolve(&self, forced: Option<&Path>) -> Resolution {
        if forced.is_some() {
            return crate::resolve_command(self.command, forced);
        }
        let binary = if cfg!(windows) {
            format!("{}.exe", self.command)
        } else {
            self.command.into()
        };
        if let Some(path) = which(&binary) {
            return Resolution::Executable(path);
        }
        let dir = match self.id {
            "goose" => std::env::var_os("GOOSE_BIN_DIR").map(std::path::PathBuf::from),
            "fx" => std::env::var_os("FX_INSTALL_DIR").map(std::path::PathBuf::from),
            "cursor-agent" if cfg!(windows) => {
                openremote_harness::paths::local_app_data().map(|p| p.join("cursor-agent"))
            }
            "devin" if cfg!(windows) => {
                openremote_harness::paths::local_app_data().map(|p| p.join("devin/cli/bin"))
            }
            "kimi" => std::env::var_os("KIMI_INSTALL_DIR")
                .map(std::path::PathBuf::from)
                .or_else(|| home_dir().map(|p| p.join(".kimi-code")))
                .map(|p| p.join("bin")),
            "droid" if cfg!(windows) => home_dir().map(|p| p.join("bin")),
            "droid" => home_dir().map(|p| p.join(".factory/bin")),
            "kiro" => home_dir().map(|p| p.join(".kiro/bin")),
            _ => None,
        };
        if let Some(dir) = dir.filter(|p| p.is_absolute()) {
            let path = dir.join(binary);
            if path.is_file() {
                return Resolution::Executable(path);
            }
            #[cfg(windows)]
            if self.id == "cursor-agent" {
                return cursor_package(&dir);
            }
        }
        // On Windows npm puts an extensionless POSIX script next to a .cmd.
        // Neither is an executable. Run the package's declared bin with Node.
        #[cfg(windows)]
        if let (Some(package), Some(node)) = (self.npm, which("node.exe")) {
            for root in openremote_harness::paths::npm_packages(package) {
                if let Some(script) = package_bin(&root, package, self.command) {
                    return Resolution::NodeScript { node, script };
                }
            }
        }
        Resolution::Unavailable
    }
}

// Cursor's Windows installer can ship a .cmd launcher rather than an
// executable. Use its bundled Node and entry point from one complete release,
// never the generic "agent" command another product might own.
#[cfg(any(windows, test))]
fn cursor_package(dir: &Path) -> Resolution {
    let Ok(versions) = std::fs::read_dir(dir.join("versions")) else {
        return Resolution::Unavailable;
    };
    versions
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            // Release names are date-prefixed, e.g. 2026.12.29-c9d2c23.
            let (date, build) = name.split_once('-')?;
            if date.len() != 10 || build.is_empty() || !build.bytes().all(|b| b.is_ascii_hexdigit())
            {
                return None;
            }
            let node = entry.path().join("node.exe");
            let script = entry.path().join("index.js");
            (node.is_file() && script.is_file())
                .then_some((name, Resolution::NodeScript { node, script }))
        })
        .max_by(|a, b| a.0.cmp(&b.0))
        .map_or(Resolution::Unavailable, |(_, launch)| launch)
}

#[cfg(any(windows, test))]
fn package_bin(root: &Path, package: &str, command: &str) -> Option<std::path::PathBuf> {
    let manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(root.join("package.json")).ok()?).ok()?;
    if manifest["name"] != package {
        return None;
    }
    let bin = &manifest["bin"];
    let path = Path::new(bin[command].as_str().or_else(|| bin.as_str())?);
    if !path.components().all(|part| {
        matches!(
            part,
            std::path::Component::Normal(_) | std::path::Component::CurDir
        )
    }) {
        return None;
    }
    let script = root.join(path);
    script.is_file().then_some(script)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_apps_are_distinct_and_use_vendor_arguments() {
        let configs = APPS.iter().map(App::config).collect::<Vec<_>>();
        crate::config::validate_all(&configs).unwrap();
        assert_eq!(configs.len(), 12);
        for config in configs {
            assert!(config.is_known_app());
            let expected = match config.id.as_str() {
                "droid" => vec!["exec", "--output-format", "acp"],
                "gemini" | "qwen" | "auggie" | "codebuddy" | "copilot" => vec!["--acp"],
                _ => vec!["acp"],
            };
            assert_eq!(config.args, expected);
        }
        assert_eq!(find("kiro").unwrap().command, "kiro-cli");
    }

    #[test]
    fn cursor_uses_a_complete_windows_release_not_a_staged_update() {
        let dir = tempfile::tempdir().unwrap();
        let versions = dir.path().join("versions");
        for name in [
            "2026.12.29-c9d2c23",
            "2026.12.30-abcd",
            "2026.12.31-abcd.previous",
        ] {
            let path = versions.join(name);
            std::fs::create_dir_all(&path).unwrap();
            std::fs::write(path.join("node.exe"), "").unwrap();
            if name != "2026.12.30-abcd" {
                std::fs::write(path.join("index.js"), "").unwrap();
            }
        }
        let release = versions.join("2026.12.29-c9d2c23");
        assert_eq!(
            cursor_package(dir.path()),
            Resolution::NodeScript {
                node: release.join("node.exe"),
                script: release.join("index.js"),
            }
        );
    }

    #[test]
    fn npm_launch_uses_the_named_entry_inside_the_package() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(root.join("run.mjs"), "").unwrap();
        let manifest = root.join("package.json");
        std::fs::write(&manifest, r#"{"name":"@a/b","bin":{"b":"run.mjs"}}"#).unwrap();
        assert_eq!(package_bin(root, "@a/b", "b"), Some(root.join("run.mjs")));
        assert_eq!(package_bin(root, "@a/c", "b"), None);
        assert_eq!(package_bin(root, "@a/b", "c"), None);
        std::fs::write(&manifest, r#"{"name":"@a/b","bin":"../run.mjs"}"#).unwrap();
        assert_eq!(package_bin(root, "@a/b", "b"), None);
    }
}

// Reads the shell's feature manifests: one `features/<id>.json` per feature,
// `{ "commands": [...], "platform": "desktop" | "mobile" | "all" }`
// (docs/shell-features.md). `build.rs` adds the commands to the app manifest
// so Tauri generates their `allow-<command>` permissions; the crate's test
// build includes this file too, so the rules below have unit tests.
//
// `scripts/check-tab-acl.mjs` applies the same shape rules and then checks the
// grants and the handler blocks. Keep the two in step.

use std::fs;
use std::path::Path;

/// Where a feature's commands are handled and granted.
pub const PLATFORMS: &[&str] = &["desktop", "mobile", "all"];

/// One feature's manifest, as read from `features/<id>.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeatureManifest {
    pub id: String,
    pub commands: Vec<String>,
    pub platform: String,
}

/// A feature id: lowercase letters, digits and single hyphens, starting with
/// a letter. The same id names the console's `src/features/<id>/` folder.
pub fn valid_id(id: &str) -> bool {
    let mut chars = id.chars();
    matches!(chars.next(), Some('a'..='z'))
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !id.ends_with('-')
        && !id.contains("--")
}

/// A Tauri command name: snake case, starting with a letter.
pub fn valid_command(name: &str) -> bool {
    let mut chars = name.chars();
    matches!(chars.next(), Some('a'..='z'))
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        && !name.ends_with('_')
        && !name.contains("__")
}

/// Reads every `*.json` in `dir`, sorted by name. A missing folder is no
/// features. `declared` is the shell's own command list: a feature may not
/// declare one of those again, nor one another feature declares.
pub fn read(dir: &Path, declared: &[&str]) -> Result<Vec<FeatureManifest>, String> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(format!("{}: cannot be read: {err}", dir.display())),
    };
    let mut paths = Vec::new();
    for entry in entries {
        let path = entry
            .map_err(|err| format!("{}: cannot be read: {err}", dir.display()))?
            .path();
        if path.extension().and_then(|ext| ext.to_str()) == Some("json") {
            paths.push(path);
        }
    }
    paths.sort();

    let mut manifests: Vec<FeatureManifest> = Vec::new();
    for path in paths {
        let manifest = parse(&path)?;
        for command in &manifest.commands {
            if declared.contains(&command.as_str()) {
                return Err(format!(
                    "{}: \"{command}\" is already in build.rs COMMANDS; a command is declared in one place",
                    path.display()
                ));
            }
            if let Some(other) = manifests
                .iter()
                .find(|other| other.commands.contains(command))
            {
                return Err(format!(
                    "{}: \"{command}\" is already declared by features/{}.json",
                    path.display(),
                    other.id
                ));
            }
        }
        manifests.push(manifest);
    }
    Ok(manifests)
}

fn parse(path: &Path) -> Result<FeatureManifest, String> {
    let at = path.display();
    let id = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or_default()
        .to_string();
    if !valid_id(&id) {
        return Err(format!(
            "{at}: \"{id}\" is not a feature id (lowercase letters, digits and single hyphens, starting with a letter)"
        ));
    }
    let text = fs::read_to_string(path).map_err(|err| format!("{at}: cannot be read: {err}"))?;
    // Windows editors may save a byte order mark; it is not part of the JSON.
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|err| format!("{at}: does not parse: {err}"))?;
    let object = value
        .as_object()
        .ok_or_else(|| format!("{at}: is not an object"))?;
    if let Some(key) = object
        .keys()
        .find(|key| !matches!(key.as_str(), "commands" | "platform"))
    {
        return Err(format!(
            "{at}: unknown key \"{key}\"; a manifest has \"commands\" and \"platform\" only"
        ));
    }

    let list = object
        .get("commands")
        .and_then(|commands| commands.as_array())
        .ok_or_else(|| format!("{at}: needs a \"commands\" list"))?;
    if list.is_empty() {
        return Err(format!(
            "{at}: lists no command; a feature without shell commands needs no manifest"
        ));
    }
    let mut commands: Vec<String> = Vec::new();
    for entry in list {
        let name = entry
            .as_str()
            .ok_or_else(|| format!("{at}: command {entry} is not a string"))?;
        if !valid_command(name) {
            return Err(format!(
                "{at}: \"{name}\" is not a command name (snake case, starting with a letter)"
            ));
        }
        if commands.iter().any(|seen| seen == name) {
            return Err(format!("{at}: lists \"{name}\" twice"));
        }
        commands.push(name.to_string());
    }

    let platform = object
        .get("platform")
        .and_then(|platform| platform.as_str())
        .ok_or_else(|| format!("{at}: needs a \"platform\": one of {PLATFORMS:?}"))?;
    if !PLATFORMS.contains(&platform) {
        return Err(format!(
            "{at}: platform \"{platform}\" is not one of {PLATFORMS:?}"
        ));
    }

    Ok(FeatureManifest {
        id,
        commands,
        platform: platform.to_string(),
    })
}

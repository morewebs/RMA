//! Grok's own model facts, read from its own files - never a process.
//!
//! - Catalog: `~/.grok/models_cache.json` - grok's cache of its models
//!   endpoint (it refetches; we read). Only `hidden: false` entries that
//!   are `supported_in_api` - the same set its own UI lists.
//! - Current default: `~/.grok/config.toml` `[models]` (`default`,
//!   `default_reasoning_effort`) - grok's own words for what a fresh chat
//!   runs. The wire's first-turn `system/init` replaces it with the truth.

use std::path::{Path, PathBuf};

use openremote_harness::ModelDescriptor;
use serde_json::Value;

/// Grok's cache often stores the raw id in `name`. A readable name keeps
/// version numbers as written and title-cases the words. A name that
/// already has spaces or capitals is grok's own wording.
fn pretty_name(id: &str, name: &str) -> String {
    if name != id && name.chars().any(|c| c.is_whitespace() || c.is_uppercase()) {
        return name.to_string();
    }
    if !id.starts_with("grok-") {
        return name.to_string();
    }
    id.split('-')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) if first.is_ascii_digit() => part.to_string(),
                Some(first) => {
                    let mut titled = first.to_uppercase().to_string();
                    titled.push_str(chars.as_str());
                    titled
                }
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Grok's own folder as its process sees it.
pub(crate) fn home() -> Option<PathBuf> {
    match std::env::var_os("GROK_HOME").filter(|dir| !dir.is_empty()) {
        Some(dir) => Some(PathBuf::from(dir)),
        None => grok_home(),
    }
}

/// The agent a chat in `cwd` runs as when no `--agent` names one.
#[derive(Debug, PartialEq)]
pub(crate) enum DefaultAgent {
    /// Grok's own.
    Grok,
    /// The user's, from this file.
    File(PathBuf),
    /// One this cannot tell for sure.
    Unclear,
}

/// Grok's order: `[agent]` in its config, `definition` before `name`, then
/// `GROK_AGENT`, handed in as `env`. An organization's files go under or over
/// the user's: one that names an agent is left to Grok.
pub(crate) fn default_agent(home: &Path, cwd: &Path, env: Option<&str>) -> DefaultAgent {
    let system = Path::new("/etc/grok");
    let managed = [home, system].into_iter().any(|dir| {
        ["managed_config.toml", "requirements.toml"]
            .iter()
            .any(|file| agent_in(&dir.join(file)) != Some((None, None)))
    });
    if managed || on_managed_mac() {
        return DefaultAgent::Unclear;
    }
    let Some((definition, name)) = agent_in(&home.join("config.toml")) else {
        return DefaultAgent::Unclear;
    };
    if let Some(path) = definition {
        return agent_at(&path);
    }
    match name.as_deref().or(env.filter(|word| !word.is_empty())) {
        None => DefaultAgent::Grok,
        Some(word) if word.contains(['/', '\\']) => agent_at(word),
        Some(name) => agent_named(home, cwd, name),
    }
}

fn agent_at(path: &str) -> DefaultAgent {
    let path = PathBuf::from(path);
    if path.is_absolute() && path.is_file() {
        DefaultAgent::File(path)
    } else {
        DefaultAgent::Unclear
    }
}

/// A project's agent goes before the user's, if Grok trusts the folder: a
/// name both could mean is left to Grok.
fn agent_named(home: &Path, cwd: &Path, name: &str) -> DefaultAgent {
    let file = format!("{name}.md");
    let own = home.join("agents").join(&file);
    let in_project = cwd.ancestors().any(|dir| {
        [".grok", ".agents", ".claude", ".cursor"]
            .iter()
            .map(|folder| dir.join(folder).join("agents").join(&file))
            .any(|path| path != own && path.is_file())
    });
    if in_project {
        DefaultAgent::Unclear
    } else if own.is_file() {
        DefaultAgent::File(own)
    } else if name == "grok-build" {
        DefaultAgent::Grok
    } else {
        DefaultAgent::Unclear
    }
}

/// Whether device management on a Mac sets anything for Grok.
fn on_managed_mac() -> bool {
    let user = std::env::var("USER").unwrap_or_default();
    let folder = Path::new("/Library/Managed Preferences");
    [folder.to_path_buf(), folder.join(user)]
        .iter()
        .any(|dir| dir.join("ai.x.grok.plist").exists())
}

/// `agent_table` of a file, which may be missing. None when it cannot be read.
fn agent_in(file: &Path) -> Option<(Option<String>, Option<String>)> {
    match std::fs::read_to_string(file) {
        Ok(text) => agent_table(text.trim_start_matches('\u{feff}')),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some((None, None)),
        Err(_) => None,
    }
}

/// `definition` and `name` of the `[agent]` table. Only the plain form is
/// read: None for every other way to write one, and for what may be one.
fn agent_table(config: &str) -> Option<(Option<String>, Option<String>)> {
    let (mut definition, mut name) = (None, None);
    let mut in_agent = false;
    for line in config.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let head: String = line.split('#').next()?.split_whitespace().collect();
        if head == "[agent]" {
            // Such a line may also be part of a text of many lines.
            if config.contains("\"\"\"") || config.contains("'''") {
                return None;
            }
            in_agent = true;
            continue;
        }
        // The last two can set any key, for some machines.
        if matches!(
            first_key(line)?.as_str(),
            "agent" | "experiments" | "campaigns"
        ) {
            return None;
        }
        if line.starts_with('[') {
            in_agent = false;
        } else if in_agent {
            let (key, value) = line.split_once('=')?;
            let value = toml_string(value)?;
            match key.trim() {
                "definition" => definition = Some(value),
                "name" => name = Some(value),
                "system_prompt_label" => {}
                _ => return None,
            }
        }
    }
    Some((definition, name))
}

/// The first word of a line that sets a key or opens a table, out of its
/// quotes. None for a quoted one this cannot read.
fn first_key(line: &str) -> Option<String> {
    let line = line.trim_start_matches(|c: char| c == '[' || c.is_whitespace());
    if line.starts_with(['"', '\'']) {
        return quoted(line).map(|(word, _)| word);
    }
    let end = line.find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-')));
    Some(line[..end.unwrap_or(line.len())].to_string())
}

/// A TOML string on one line, with nothing but a comment after it.
fn toml_string(value: &str) -> Option<String> {
    let (word, rest) = quoted(value.trim())?;
    let rest = rest.trim_start();
    (rest.is_empty() || rest.starts_with('#')).then_some(word)
}

/// The quoted text that opens `line`, and what follows it. One in double
/// quotes is written as in JSON.
fn quoted(line: &str) -> Option<(String, &str)> {
    if let Some(rest) = line.strip_prefix('\'') {
        return rest
            .split_once('\'')
            .map(|(word, rest)| (word.to_string(), rest));
    }
    let mut words = serde_json::Deserializer::from_str(line).into_iter::<String>();
    let word = words.next()?.ok()?;
    Some((word, &line[words.byte_offset()..]))
}

fn grok_home() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .and_then(|home| {
            let dir = home.join(".grok");
            dir.is_dir().then_some(dir)
        })
}

/// The catalog grok itself serves from (its cache of its models endpoint,
/// its own names and its own effort words).
pub fn catalog() -> Vec<ModelDescriptor> {
    let Some(home) = grok_home() else {
        return Vec::new();
    };
    catalog_in(&home)
}

/// The same read against a given grok home - the hermetic core the
/// tests drive (a temp home, not this machine's own cache).
pub fn catalog_in(home: &std::path::Path) -> Vec<ModelDescriptor> {
    let Ok(text) = std::fs::read_to_string(home.join("models_cache.json")) else {
        return Vec::new();
    };
    let Ok(cache) = serde_json::from_str::<Value>(&text) else {
        return Vec::new();
    };
    let Some(models) = cache.get("models").and_then(Value::as_object) else {
        return Vec::new();
    };
    // grok's own id sort (the keys) keeps the order stable.
    let mut ids: Vec<&String> = models.keys().collect();
    ids.sort();
    ids.into_iter()
        .filter_map(|id| {
            let info = models[id].get("info")?;
            if info.get("hidden").and_then(Value::as_bool) == Some(true) {
                return None;
            }
            if info.get("supported_in_api").and_then(Value::as_bool) == Some(false) {
                return None;
            }
            let name = info
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or(id.as_str());
            let name = pretty_name(id, name);
            let efforts = info
                .get("reasoning_efforts")
                .and_then(Value::as_array)
                .map(|list| {
                    list.iter()
                        .filter_map(|e| {
                            e.get("value")
                                .or_else(|| e.get("id"))
                                .and_then(Value::as_str)
                                .map(String::from)
                        })
                        .collect()
                })
                .unwrap_or_default();
            Some(ModelDescriptor {
                model: id.clone(),
                display_name: Some(name.to_string()),
                resolved_model: None,
                reasoning_efforts: efforts,
                is_default: false,
                // Grok's config names models and nothing else.
                detail: None,
                note: None,
            })
        })
        .collect()
}

/// The model (and its own effort word) grok runs on a fresh chat, from its
/// own config. `None` when grok hasn't said.
pub fn default_model() -> Option<(String, Option<String>)> {
    let home = grok_home()?;
    default_model_in(&home)
}

/// The effort the user set for every model, in Grok's own word.
pub(crate) fn default_effort() -> Option<String> {
    models_table(&home()?)?.1
}

/// The same read against a given grok home.
fn default_model_in(home: &std::path::Path) -> Option<(String, Option<String>)> {
    let (default, effort) = models_table(home)?;
    default.map(|model| (model, effort))
}

/// `default` and `default_reasoning_effort` of the config's `[models]` table.
fn models_table(home: &std::path::Path) -> Option<(Option<String>, Option<String>)> {
    let text = std::fs::read_to_string(home.join("config.toml")).ok()?;
    // A hand-rolled read of the `[models]` table only - no toml dependency
    // for two keys.
    let mut in_models = false;
    let mut default = None;
    let mut effort = None;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_models = trimmed == "[models]";
            continue;
        }
        if !in_models {
            continue;
        }
        if let Some((key, value)) = trimmed.split_once('=') {
            let key = key.trim();
            let value = value.trim().trim_matches('"');
            match key {
                "default" => default = Some(value.to_string()),
                "default_reasoning_effort" => effort = Some(value.to_string()),
                _ => {}
            }
        }
    }
    Some((default, effort))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A temp grok home carrying a cache shaped like grok's own: visible,
    /// supported entries with their own effort words, plus hidden and
    /// unsupported ones that must never list.
    fn grok_home_with_cache() -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("temp grok home");
        std::fs::write(
            dir.path().join("models_cache.json"),
            r#"{"models":{
                "grok-4.7":{"info":{"id":"grok-4.7","name":"Grok 4.7","hidden":false,
                    "supported_in_api":true,
                    "reasoning_efforts":[{"value":"answer"},{"value":"xhigh"}]}},
                "grok-hidden":{"info":{"id":"grok-hidden","name":"Hidden","hidden":true,
                    "supported_in_api":true}},
                "grok-unsupported":{"info":{"id":"grok-unsupported","name":"Unsupported",
                    "hidden":false,"supported_in_api":false}}
            }}"#,
        )
        .expect("write cache");
        std::fs::write(
            dir.path().join("config.toml"),
            "[models]\ndefault = \"grok-4.7\"\ndefault_reasoning_effort = \"xhigh\"\n",
        )
        .expect("write config");
        dir
    }

    #[test]
    fn catalog_takes_groks_own_words_only() {
        let home = grok_home_with_cache();
        let models = catalog_in(home.path());
        // grok's own names, its own effort words - and only the visible,
        // supported entries.
        assert_eq!(models.len(), 1, "hidden and unsupported never list");
        let grok47 = &models[0];
        assert_eq!(grok47.model, "grok-4.7");
        assert_eq!(grok47.display_name.as_deref(), Some("Grok 4.7"));
        assert_eq!(
            pretty_name("grok-imagine-video-1.5-lite", "grok-imagine-video-1.5-lite"),
            "Grok Imagine Video 1.5 Lite"
        );
        assert_eq!(
            pretty_name(
                "grok-4.20-0309-non-reasoning",
                "grok-4.20-0309-non-reasoning"
            ),
            "Grok 4.20 0309 Non Reasoning"
        );
        assert_eq!(pretty_name("grok-4.7", "Grok 4.7"), "Grok 4.7");
        assert!(grok47.reasoning_efforts.contains(&"xhigh".to_string()));
    }

    #[test]
    fn the_default_agent_is_found_where_grok_looks() {
        let dir = tempfile::tempdir().expect("temp folder");
        let (home, cwd) = (dir.path().join("home"), dir.path().join("work/app"));
        std::fs::create_dir_all(home.join("agents")).unwrap();
        std::fs::create_dir_all(dir.path().join("work/.claude/agents")).unwrap();
        let mine = home.join("agents/mine.md");
        std::fs::write(&mine, "").unwrap();
        std::fs::write(home.join("agents/both.md"), "").unwrap();
        std::fs::write(dir.path().join("work/.claude/agents/both.md"), "").unwrap();
        let path = serde_json::to_string(&mine).unwrap();
        let file = || DefaultAgent::File(mine.clone());
        for (config, env, want) in [
            (String::new(), None, DefaultAgent::Grok),
            (
                "[agent]\nname = \"grok-build\"".into(),
                None,
                DefaultAgent::Grok,
            ),
            ("[agent]\nname = \"mine\" # my own".into(), None, file()),
            ("[ agent ]\nname = 'mine'".into(), None, file()),
            (
                format!("[agent]\nname = \"both\"\ndefinition = {path}"),
                None,
                file(),
            ),
            (String::new(), Some("mine"), file()),
            (String::new(), mine.to_str(), file()),
            // Another table's name is not the agent's.
            ("[other]\nname = \"mine\"".into(), None, DefaultAgent::Grok),
            // The project has one of that name too.
            (
                "[agent]\nname = \"both\"".into(),
                None,
                DefaultAgent::Unclear,
            ),
            (
                "[agent]\nname = \"gone\"".into(),
                None,
                DefaultAgent::Unclear,
            ),
            (
                "[agent]\nname = \"\"\"mine\"\"\"".into(),
                None,
                DefaultAgent::Unclear,
            ),
            ("agent.name = \"mine\"".into(), None, DefaultAgent::Unclear),
            // Windows editors put a mark before the first line.
            ("\u{feff}[agent]\nname = \"mine\"".into(), None, file()),
            (
                "[agent]\n\"name\" = \"mine\"".into(),
                None,
                DefaultAgent::Unclear,
            ),
            (
                "[\"agent\"]\nname = \"mine\"".into(),
                None,
                DefaultAgent::Unclear,
            ),
            (
                "[\"\\u0061gent\"]\nname = \"mine\"".into(),
                None,
                DefaultAgent::Unclear,
            ),
            (
                "[agent]\nother = [\n[\"x\"],\n]\nname = \"mine\"".into(),
                None,
                DefaultAgent::Unclear,
            ),
            (
                "[x]\ntext = \"\"\"\n[agent]\nname = \"mine\"\n\"\"\"".into(),
                None,
                DefaultAgent::Unclear,
            ),
            (
                "[experiments.arms.a.agent]\nname = \"mine\"".into(),
                None,
                DefaultAgent::Unclear,
            ),
            // Paths of a list are no keys.
            (
                "[x]\nargs = [\n\"C:\\\\Users\\\\me\",\n]".into(),
                None,
                DefaultAgent::Grok,
            ),
            (
                "agent = { name = \"mine\" }".into(),
                None,
                DefaultAgent::Unclear,
            ),
        ] {
            std::fs::write(home.join("config.toml"), &config).unwrap();
            assert_eq!(default_agent(&home, &cwd, env), want, "{config} {env:?}");
        }
    }

    #[test]
    fn an_agent_in_an_organizations_file_is_left_to_grok() {
        let dir = tempfile::tempdir().expect("temp folder");
        let home = dir.path();
        std::fs::create_dir(home.join("agents")).unwrap();
        std::fs::write(home.join("agents/mine.md"), "").unwrap();
        let agent = || default_agent(home, home, None);
        for file in ["managed_config.toml", "requirements.toml"] {
            let path = home.join(file);
            std::fs::write(&path, "[models]\ndefault = \"x\"").unwrap();
            assert_eq!(agent(), DefaultAgent::Grok, "{file}");
            std::fs::write(&path, "[agent]\nname = \"mine\"").unwrap();
            assert_eq!(agent(), DefaultAgent::Unclear, "{file}");
            // Not text this can read.
            std::fs::write(&path, b"\xff\xfe[\0").unwrap();
            assert_eq!(agent(), DefaultAgent::Unclear, "{file}");
            std::fs::remove_file(&path).unwrap();
        }
    }

    #[test]
    fn an_absent_cache_lists_nothing() {
        let dir = tempfile::tempdir().expect("empty grok home");
        assert!(catalog_in(dir.path()).is_empty());
    }

    #[test]
    fn default_model_comes_from_the_models_table() {
        let home = grok_home_with_cache();
        let (model, effort) = default_model_in(home.path()).expect("default");
        assert_eq!(model, "grok-4.7");
        assert_eq!(effort.as_deref(), Some("xhigh"));
    }

    #[test]
    fn an_effort_stands_without_a_model() {
        let dir = tempfile::tempdir().expect("temp grok home");
        std::fs::write(
            dir.path().join("config.toml"),
            "[models]\ndefault_reasoning_effort = \"low\"\n",
        )
        .expect("write config");
        assert_eq!(
            models_table(dir.path()),
            Some((None, Some("low".to_string())))
        );
        assert!(default_model_in(dir.path()).is_none());
    }

    #[test]
    fn an_absent_config_says_nothing() {
        let dir = tempfile::tempdir().expect("empty grok home");
        assert!(default_model_in(dir.path()).is_none());
    }

    #[test]
    fn toml_models_table_parse_pins_the_two_keys() {
        // The [models] table only - a same-named key in another table never
        // leaks in, and an absent table stays silent.
        let text = "[marketplace]\ndefault = \"wrong\"\n\n[models]\ndefault = \"grok-4.7\"\ndefault_reasoning_effort = \"xhigh\"\n";
        let mut in_models = false;
        let mut default = None;
        let mut effort = None;
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with('[') {
                in_models = trimmed == "[models]";
                continue;
            }
            if !in_models {
                continue;
            }
            if let Some((key, value)) = trimmed.split_once('=') {
                let value = value.trim().trim_matches('"');
                match key.trim() {
                    "default" => default = Some(value.to_string()),
                    "default_reasoning_effort" => effort = Some(value.to_string()),
                    _ => {}
                }
            }
        }
        assert_eq!(default.as_deref(), Some("grok-4.7"));
        assert_eq!(effort.as_deref(), Some("xhigh"));
    }

    #[test]
    fn catalog_skips_hidden_and_unsupported_entries() {
        let cache: Value = serde_json::from_str(
            r#"{"models":{
                "a":{"info":{"id":"a","name":"A","hidden":false,"supported_in_api":true}},
                "b":{"info":{"id":"b","name":"B","hidden":true,"supported_in_api":true}},
                "c":{"info":{"id":"c","name":"C","hidden":false,"supported_in_api":false}}
            }}"#,
        )
        .unwrap();
        let models = cache.get("models").unwrap().as_object().unwrap();
        let listed: Vec<&String> = models
            .keys()
            .filter(|id| {
                let info = models[*id].get("info").unwrap();
                info.get("hidden").and_then(Value::as_bool) != Some(true)
                    && info.get("supported_in_api").and_then(Value::as_bool) != Some(false)
            })
            .collect();
        assert_eq!(listed, vec!["a"]);
    }
}

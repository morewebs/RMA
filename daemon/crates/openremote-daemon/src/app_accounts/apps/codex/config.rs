//! The person's `config.toml` in an added Codex account. Codex writes to the
//! account's own one too (the folders it trusts, for one), so the two are
//! merged entry by entry: what RMA brought follows the person's file, and
//! what Codex wrote or changed there stays.

use std::collections::BTreeMap;
use std::path::Path;

use openremote_core::fsx::write_private;
use toml::{Table, Value};

use crate::app_accounts::setup::digest;
use crate::plugin_runtime::scope::is_link;

const FILE: &str = "config.toml";
/// What each entry RMA brought looked like, by its place in the file.
const BROUGHT: &str = ".rma-config.json";

/// Never brought: how Codex signs in, where it sends requests, where it keeps
/// its state, and plugins, whose files are not brought either.
const LEFT_OUT: &[&str] = &[
    "chatgpt_base_url",
    "cli_auth_credentials_store",
    "marketplaces",
    "mcp_oauth_credentials_store",
    "model_provider",
    "model_providers",
    "oss_provider",
    "plugins",
    "sqlite_home",
];

/// Names of a file, which Codex reads from the folder of the config.
const FILES: &[&str] = &[
    "config_file",
    "experimental_compact_prompt_file",
    "experimental_instructions_file",
    "model_catalog_json",
    "model_instructions_file",
];

/// A top-level value, or one entry of a top-level table.
type Place = (String, Option<String>);
type Brought = BTreeMap<String, String>;

pub(super) fn bring(own: &Path, home: &Path) -> Result<(), String> {
    let failed = |_| "Couldn't bring your config.toml into the account.".to_string();
    let to = home.join(FILE);
    if is_link(&to) {
        return Ok(());
    }
    let read = |path: &Path| match std::fs::read_to_string(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(failed(error)),
        text => Ok(text.ok()),
    };
    let here = read(&to)?;
    // Without the account's file, nothing in it was brought.
    let mut brought: Brought = here
        .as_ref()
        .and_then(|_| std::fs::read(home.join(BROUGHT)).ok())
        .and_then(|raw| serde_json::from_slice(&raw).ok())
        .unwrap_or_default();
    let unreadable = |_| "Couldn't read config.toml, so it isn't in the account.".to_string();
    let mut theirs: Table = read(&own.join(FILE))?
        .unwrap_or_default()
        .parse()
        .map_err(unreadable)?;
    clean(&mut theirs, None);
    find_files(&mut theirs, own);
    let before: Table = here
        .as_deref()
        .unwrap_or_default()
        .parse()
        .map_err(unreadable)?;
    let mut after = before.clone();
    let known = brought.clone();
    merge(&theirs, &mut after, &mut brought);
    if after != before {
        let text = toml::to_string(&after).map_err(|_| "Couldn't write config.toml.")?;
        write_private(&to, text.as_bytes()).map_err(failed)?;
    }
    if brought != known {
        let bytes = serde_json::to_vec(&brought).map_err(|error| error.to_string())?;
        write_private(&home.join(BROUGHT), &bytes).map_err(failed)?;
    }
    Ok(())
}

/// Takes out what would sign in or connect the account another way.
/// `provider` is the one a profile inherits.
fn clean(config: &mut Table, provider: Option<&str>) {
    let own = config.get("model_provider").and_then(Value::as_str);
    let provider = own.or(provider).map(str::to_owned);
    // Another provider's model is not one a ChatGPT account has.
    let foreign = provider.as_deref().is_some_and(|name| name != "openai");
    config.retain(|name, _| {
        let of_model = matches!(name, "model" | "review_model")
            || (name.starts_with("model_") && name != "model_instructions_file");
        !(LEFT_OUT.contains(&name)
            || name.starts_with("forced_")
            || name.ends_with("_base_url")
            || (foreign && of_model))
    });
    if let Some(Value::Table(profiles)) = config.get_mut("profiles") {
        for (_, profile) in profiles.iter_mut() {
            if let Value::Table(profile) = profile {
                clean(profile, provider.as_deref());
            }
        }
    }
}

/// Points at the person's files from wherever the config is.
fn find_files(config: &mut Table, own: &Path) {
    for (name, value) in config.iter_mut() {
        match value {
            Value::String(path) if FILES.contains(&name.as_str()) => {
                if !path.starts_with('~') {
                    // An absolute one stays as it is.
                    *path = own.join(&*path).to_string_lossy().into_owned();
                }
            }
            Value::Table(table) if name != "mcp_servers" => find_files(table, own),
            _ => {}
        }
    }
}

fn entries(config: &Table) -> BTreeMap<Place, &Value> {
    let mut entries = BTreeMap::new();
    for (name, value) in config {
        match value {
            Value::Table(table) => entries.extend(
                table
                    .iter()
                    .map(|(key, value)| ((name.clone(), Some(key.clone())), value)),
            ),
            value => {
                entries.insert((name.clone(), None), value);
            }
        }
    }
    entries
}

fn key((name, entry): &Place) -> String {
    serde_json::json!([name, entry]).to_string()
}

fn mark(value: &Value) -> String {
    digest(value.to_string().as_bytes())
}

fn merge(theirs: &Table, here: &mut Table, brought: &mut Brought) {
    let theirs = entries(theirs);
    let there = entries(here)
        .into_iter()
        .map(|(place, value)| (place, mark(value)))
        .collect::<BTreeMap<_, _>>();
    for (place, value) in &theirs {
        let key = key(place);
        let follow = match (there.get(place), brought.get(&key)) {
            // Codex took it out, or has one of its own.
            (None, Some(_)) | (Some(_), None) => false,
            (None, None) => true,
            (Some(now), Some(before)) => now == before,
        };
        if follow && put(here, place, (*value).clone()) {
            brought.insert(key, mark(value));
        }
    }
    let kept = theirs.keys().map(key).collect::<Vec<_>>();
    for (place, now) in &there {
        let key = key(place);
        if !kept.contains(&key) && brought.get(&key) == Some(now) {
            take(here, place);
        }
    }
    brought.retain(|key, _| kept.contains(key));
}

/// Whether it fits: a value never takes the place of a table, or a table of
/// a value.
fn put(here: &mut Table, (name, entry): &Place, value: Value) -> bool {
    match entry {
        None => {
            if here.get(name).is_some_and(Value::is_table) {
                return false;
            }
            here.insert(name.clone(), value);
            true
        }
        Some(entry) => {
            let table = here
                .entry(name.clone())
                .or_insert_with(|| Value::Table(Table::new()));
            let Value::Table(table) = table else {
                return false;
            };
            table.insert(entry.clone(), value);
            true
        }
    }
}

fn take(here: &mut Table, (name, entry): &Place) {
    let Some(entry) = entry else {
        here.remove(name);
        return;
    };
    if let Some(Value::Table(table)) = here.get_mut(name) {
        table.remove(entry);
        if table.is_empty() {
            here.remove(name);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Homes(tempfile::TempDir);

    impl Homes {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            for home in ["own", "home"] {
                std::fs::create_dir(dir.path().join(home)).unwrap();
            }
            Self(dir)
        }

        fn write(&self, home: &str, text: &str) {
            std::fs::write(self.0.path().join(home).join(FILE), text).unwrap();
        }

        /// The account's config after the person's was brought.
        fn brought(&self) -> Table {
            let home = self.0.path().join("home");
            bring(&self.0.path().join("own"), &home).unwrap();
            let text = std::fs::read_to_string(home.join(FILE)).unwrap_or_default();
            text.parse().unwrap()
        }
    }

    #[test]
    fn no_login_provider_or_address_comes_along() {
        let homes = Homes::new();
        homes.write(
            "own",
            r#"
model = "gpt-made-up"
approval_policy = "on-request"
cli_auth_credentials_store = "keyring"
forced_login_method = "api"
forced_chatgpt_workspace_id = "made-up"
chatgpt_base_url = "https://example.test"
openai_base_url = "https://example.test"
model_instructions_file = "mine.md"
sqlite_home = "/elsewhere"

[model_providers.mine]
base_url = "https://example.test"
experimental_bearer_token = "made-up-secret"

[mcp_servers.docs]
command = "docs"

[projects."/work"]
trust_level = "trusted"

[profiles.local]
model = "llama-made-up"
model_provider = "mine"
model_reasoning_effort = "high"
approval_policy = "never"
"#,
        );
        let config = homes.brought();
        let mut names = config.keys().map(String::as_str).collect::<Vec<_>>();
        names.sort_unstable();
        assert_eq!(
            names,
            [
                "approval_policy",
                "mcp_servers",
                "model",
                "model_instructions_file",
                "profiles",
                "projects"
            ]
        );
        let own = homes.0.path().join("own").join("mine.md");
        assert_eq!(
            config["model_instructions_file"].as_str(),
            Some(&*own.to_string_lossy())
        );
        assert_eq!(
            config["mcp_servers"]["docs"]["command"].as_str(),
            Some("docs")
        );
        assert_eq!(
            config["projects"]["/work"]["trust_level"].as_str(),
            Some("trusted")
        );
        let profile = config["profiles"]["local"].as_table().unwrap();
        assert_eq!(profile.len(), 1, "{profile}");
        assert!(!config.to_string().contains("made-up-secret"));

        // With a provider of their own, the model is that provider's.
        homes.write("own", "model = \"llama\"\nmodel_provider = \"mine\"\n");
        assert!(!homes.brought().contains_key("model"));
    }

    #[test]
    fn what_codex_wrote_in_the_account_stays() {
        let homes = Homes::new();
        homes.write(
            "home",
            "personality = \"pragmatic\"\n[projects.\"/own\"]\ntrust_level = \"trusted\"\n",
        );
        let theirs = "personality = \"friendly\"\nmodel = \"one\"\nweb_search = \"live\"\n\
            [projects.\"/work\"]\ntrust_level = \"trusted\"\n[features]\na = true\n";
        homes.write("own", theirs);
        let config = homes.brought();
        assert_eq!(config["personality"].as_str(), Some("pragmatic"));
        assert_eq!(config["model"].as_str(), Some("one"));
        assert_eq!(config["projects"].as_table().unwrap().len(), 2);

        // Codex changes one and takes one out. The rest follows the person.
        let mut changed = config.clone();
        changed.insert("web_search".into(), "disabled".into());
        changed.remove("features");
        homes.write("home", &changed.to_string());
        homes.write(
            "own",
            "model = \"two\"\nweb_search = \"cached\"\n[features]\na = true\n",
        );
        for _ in 0..2 {
            let config = homes.brought();
            assert_eq!(config["model"].as_str(), Some("two"));
            assert_eq!(config["web_search"].as_str(), Some("disabled"));
            assert_eq!(config["personality"].as_str(), Some("pragmatic"));
            assert!(!config.contains_key("features"));
            let projects = config["projects"].as_table().unwrap();
            assert_eq!(projects.keys().collect::<Vec<_>>(), ["/own"]);
        }
    }

    #[test]
    fn a_config_that_cannot_be_read_changes_nothing() {
        let homes = Homes::new();
        homes.write("own", "model = ");
        homes.write("home", "model = \"mine\"\n");
        let home = homes.0.path().join("home");
        let bring = || bring(&homes.0.path().join("own"), &home);
        assert!(bring().is_err());
        homes.write("own", "model = \"theirs\"\n");
        homes.write("home", "model = ");
        assert!(bring().is_err());
        let there = std::fs::read_to_string(home.join(FILE)).unwrap();
        assert_eq!(there, "model = ");
    }
}

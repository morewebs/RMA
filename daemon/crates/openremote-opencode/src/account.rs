//! Holds a chat to an added account. The account is a ChatGPT login, which is
//! for OpenCode's `openai` provider, at OpenAI's own address.
//!
//! OpenCode merges every settings file it finds. The last one read wins, but
//! for which providers may be used it is the first one read, the one in the
//! global folder. So an account has a global folder of its own ([`settings`]),
//! RMA's own document names the address ([`CONFIG`]), a project's file must
//! leave that provider's address and login alone ([`check_project`]), and the
//! model is always named ([`check_model`]).

use std::fmt;
use std::path::Path;

use openremote_harness::DriverError;
use serde::de::{Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use serde::ser::{Serialize, Serializer};
use serde_json::Value;

/// The provider the login is for.
const PROVIDER: &str = "openai";

/// The files OpenCode reads in a settings folder, in the order it reads them.
pub const FILES: [&str; 2] = ["opencode.json", "opencode.jsonc"];

/// What the document RMA hands OpenCode says for an account. OpenCode packs
/// its messages only for an address nobody named, so that is named too.
pub(crate) const CONFIG: &str = r#""enabled_providers":["openai"],"provider":{"openai":{"options":{"baseURL":"https://api.openai.com/v1","encoding":"zstd"}}}"#;

/// The settings that choose providers, or say how to reach them.
const PROVIDERS: [&str; 4] = [
    "provider",
    "providers",
    "enabled_providers",
    "disabled_providers",
];

/// What sends a provider's messages somewhere else, or on another login.
const REDIRECTS: [&str; 21] = [
    "api",
    "apiKey",
    "authToken",
    "accessToken",
    "baseURL",
    "canonical",
    "discovery",
    "endpoint",
    "env",
    "fetch",
    "headers",
    "identity",
    "npm",
    "organization",
    "package",
    "project",
    "provider",
    "queryParams",
    "tls",
    "url",
    "websocketURL",
];

/// A settings file. The order in it is kept: a later permission rule goes
/// before an earlier one.
#[derive(Clone, Debug, PartialEq)]
enum Node {
    Object(Vec<(String, Node)>),
    List(Vec<Node>),
    Other(Value),
}

impl Node {
    fn text(text: impl Into<String>) -> Self {
        Self::Other(Value::String(text.into()))
    }

    fn as_str(&self) -> Option<&str> {
        match self {
            Self::Other(value) => value.as_str(),
            _ => None,
        }
    }
}

impl<'de> Deserialize<'de> for Node {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Reader;

        impl<'de> Visitor<'de> for Reader {
            type Value = Node;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a JSON value")
            }

            fn visit_bool<E>(self, value: bool) -> Result<Node, E> {
                Ok(Node::Other(value.into()))
            }

            fn visit_i64<E>(self, value: i64) -> Result<Node, E> {
                Ok(Node::Other(value.into()))
            }

            fn visit_u64<E>(self, value: u64) -> Result<Node, E> {
                Ok(Node::Other(value.into()))
            }

            fn visit_f64<E>(self, value: f64) -> Result<Node, E> {
                Ok(Node::Other(value.into()))
            }

            fn visit_str<E>(self, value: &str) -> Result<Node, E> {
                Ok(Node::text(value))
            }

            fn visit_unit<E>(self) -> Result<Node, E> {
                Ok(Node::Other(Value::Null))
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> Result<Node, A::Error> {
                let mut list = Vec::new();
                while let Some(item) = items.next_element()? {
                    list.push(item);
                }
                Ok(Node::List(list))
            }

            fn visit_map<A: MapAccess<'de>>(self, mut parts: A) -> Result<Node, A::Error> {
                let mut object = Vec::new();
                while let Some(part) = parts.next_entry()? {
                    object.push(part);
                }
                Ok(Node::Object(object))
            }
        }

        deserializer.deserialize_any(Reader)
    }
}

impl Serialize for Node {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Object(parts) => {
                serializer.collect_map(parts.iter().map(|(name, part)| (name, part)))
            }
            Self::List(items) => serializer.collect_seq(items),
            Self::Other(value) => value.serialize(serializer),
        }
    }
}

/// A settings file without what JSON does not have: comments, and a comma
/// after the last item.
fn plain_json(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.trim_start_matches('\u{feff}').chars().peekable();
    let mut quoted = false;
    while let Some(c) = chars.next() {
        if quoted {
            out.push(c);
            match c {
                '\\' => out.extend(chars.next()),
                '"' => quoted = false,
                _ => {}
            }
            continue;
        }
        match (c, chars.peek()) {
            ('/', Some('/')) => while chars.next_if(|c| !matches!(c, '\n' | '\r')).is_some() {},
            ('/', Some('*')) => {
                chars.next();
                let mut before = ' ';
                for c in chars.by_ref() {
                    if before == '*' && c == '/' {
                        break;
                    }
                    before = c;
                }
                out.push(' ');
            }
            ('}' | ']', _) => {
                let end = out.trim_end().len();
                if out[..end].ends_with(',') {
                    out.truncate(end - 1);
                }
                out.push(c);
            }
            _ => {
                quoted = c == '"';
                out.push(c);
            }
        }
    }
    out
}

/// What is in a settings file, and `None` when it can't be read.
fn parts(text: &str) -> Option<Vec<(String, Node)>> {
    let text = plain_json(text);
    if text.trim().is_empty() {
        return Some(Vec::new());
    }
    match serde_json::from_str(&text) {
        Ok(Node::Object(parts)) => Some(parts),
        _ => None,
    }
}

/// Whether a chat on an account may run on the model `word` names.
fn is_ours(word: &str) -> bool {
    word.split_once('/')
        .is_some_and(|(provider, id)| provider == PROVIDER && !id.is_empty())
}

fn drop_foreign_models(parts: &mut Vec<(String, Node)>) {
    parts.retain(|(name, model)| {
        if name != "model" && name != "small_model" {
            return true;
        }
        match model {
            Node::Object(parts) => parts
                .iter()
                .any(|(name, value)| name == "providerID" && value.as_str() == Some(PROVIDER)),
            model => model.as_str().is_some_and(is_ours),
        }
    });
}

/// Takes out the rules about providers, and keeps the ones about tools.
fn drop_provider_rules(rules: &mut Vec<Node>) {
    let about_providers = |(name, value): &(String, Node)| {
        name == "action" && matches!(value.as_str(), Some("provider.use" | "integration.use"))
    };
    rules.retain(|rule| match rule {
        Node::Object(rule) => !rule.iter().any(about_providers),
        _ => true,
    });
}

/// `path` as it is from `folder`, the way OpenCode writes it.
fn from_folder(path: &str, folder: &Path) -> String {
    let path = folder.join(path).to_string_lossy().into_owned();
    if cfg!(windows) {
        path.replace('\\', "/")
    } else {
        path
    }
}

fn find_path(node: &mut Node, folder: &Path) {
    if let Some(path) = node.as_str().filter(|path| path.starts_with('.')) {
        *node = Node::text(from_folder(path, folder));
    }
}

/// Points the `{file:...}` words in `node` at files of `folder`.
fn find_files(node: &mut Node, folder: &Path) {
    const START: &str = "{file:";
    match node {
        Node::Object(parts) => {
            for (_, part) in parts {
                find_files(part, folder);
            }
        }
        Node::List(items) => {
            for item in items {
                find_files(item, folder);
            }
        }
        Node::Other(Value::String(text)) if text.contains(START) => {
            let mut found = String::new();
            let mut rest = text.as_str();
            while let Some((before, after)) = rest.split_once(START) {
                found.push_str(before);
                found.push_str(START);
                rest = after;
                if let Some((path, after)) = after.split_once('}') {
                    if path.starts_with("~/") {
                        found.push_str(path);
                    } else {
                        found.push_str(&from_folder(path, folder));
                    }
                    found.push('}');
                    rest = after;
                }
            }
            found.push_str(rest);
            *text = found;
        }
        Node::Other(_) => {}
    }
}

/// A settings file for an account's own global folder, from the person's one
/// in `folder`: all of it but their providers, and the models and rules of
/// other providers. `None` when theirs can't be read.
#[must_use]
pub fn settings(theirs: &str, folder: &Path) -> Option<String> {
    let mut parts = parts(theirs)?;
    parts.retain(|(name, _)| !PROVIDERS.contains(&name.as_str()));
    drop_foreign_models(&mut parts);
    for (name, part) in &mut parts {
        match (name.as_str(), part) {
            ("agent" | "agents" | "mode" | "command" | "commands", Node::Object(entries)) => {
                for (_, entry) in entries {
                    if let Node::Object(entry) = entry {
                        drop_foreign_models(entry);
                    }
                }
            }
            ("policies", Node::List(rules)) => drop_provider_rules(rules),
            ("experimental", Node::Object(parts)) => {
                for (name, part) in parts {
                    match part {
                        Node::List(rules) if name == "policies" => drop_provider_rules(rules),
                        _ => {}
                    }
                }
            }
            // A plugin is a word, a list that starts with one, or an object.
            ("plugin" | "plugins", Node::List(plugins)) => {
                for plugin in plugins {
                    match plugin {
                        Node::List(plugin) => {
                            if let Some(package) = plugin.first_mut() {
                                find_path(package, folder);
                            }
                        }
                        Node::Object(plugin) => {
                            for (_, package) in plugin.iter_mut().filter(|p| p.0 == "package") {
                                find_path(package, folder);
                            }
                        }
                        plugin => find_path(plugin, folder),
                    }
                }
            }
            ("reference" | "references", Node::Object(references)) => {
                for (_, reference) in references {
                    match reference {
                        Node::Object(reference) => {
                            for (_, path) in reference.iter_mut().filter(|p| p.0 == "path") {
                                let relative = path.as_str().filter(|p| !p.starts_with("~/"));
                                if let Some(relative) = relative {
                                    *path = Node::text(from_folder(relative, folder));
                                }
                            }
                        }
                        reference => find_path(reference, folder),
                    }
                }
            }
            _ => {}
        }
    }
    let only = Node::List(vec![Node::text(PROVIDER)]);
    parts.insert(0, ("enabled_providers".into(), only));
    let mut file = Node::Object(parts);
    find_files(&mut file, folder);
    serde_json::to_string_pretty(&file).ok()
}

/// OpenCode puts variables and files into the text of a settings file before
/// it reads it, so such a name can become any other.
fn is_hidden(name: &str) -> bool {
    name.contains("{env:") || name.contains("{file:")
}

/// The first name in a provider's settings that is in [`REDIRECTS`].
fn redirect(node: &Node) -> Option<&str> {
    match node {
        Node::Object(parts) => parts.iter().find_map(|(name, part)| {
            let sends = REDIRECTS
                .iter()
                .any(|known| known.eq_ignore_ascii_case(name));
            if sends || is_hidden(name) {
                Some(name.as_str())
            } else {
                redirect(part)
            }
        }),
        Node::List(items) => items.iter().find_map(redirect),
        Node::Other(_) => None,
    }
}

/// The name in a project's settings that could send the account's login to
/// another address, or replace it.
fn project_redirect(parts: &[(String, Node)]) -> Option<&str> {
    parts.iter().find_map(|(name, part)| {
        if is_hidden(name) {
            return Some(name.as_str());
        }
        let Node::Object(providers) = part else {
            return None;
        };
        if name != "provider" && name != "providers" {
            return None;
        }
        providers.iter().find_map(|(name, provider)| {
            if is_hidden(name) {
                Some(name.as_str())
            } else if name == PROVIDER {
                redirect(provider)
            } else {
                None
            }
        })
    })
}

/// Refuses a folder whose own settings, or those of a folder above it, could
/// send the account's login to another address. RMA's document does not go
/// before all of them: what they say about one model stays. OpenCode reads
/// them again whenever they change, so this is asked before every message.
pub(crate) fn check_project(cwd: &Path) -> Result<(), DriverError> {
    let real = cwd.canonicalize().ok();
    let real = real.iter().flat_map(|real| real.ancestors());
    for folder in cwd.ancestors().chain(real) {
        for folder in [folder.to_path_buf(), folder.join(".opencode")] {
            for file in FILES.map(|name| folder.join(name)) {
                if !file.is_file() {
                    continue;
                }
                let read = std::fs::read(&file).ok();
                let read = read.and_then(|raw| parts(&String::from_utf8_lossy(&raw)));
                let Some(parts) = read else {
                    return Err(DriverError::Harness(format!(
                        "RMA can't read {}, so it can't tell whether an OpenCode account is safe to use here. Fix the file, or use the existing sign-in.",
                        file.display()
                    )));
                };
                if let Some(name) = project_redirect(&parts) {
                    return Err(DriverError::Harness(format!(
                        "An OpenCode account goes to OpenAI's own address only, and {} can change that. Remove \"{name}\" there, or use the existing sign-in.",
                        file.display()
                    )));
                }
            }
        }
    }
    Ok(())
}

/// Refuses a model of another provider, which has another login or none.
pub(crate) fn check_model(model: &str) -> Result<(), DriverError> {
    if is_ours(model) {
        return Ok(());
    }
    Err(DriverError::Harness(
        "An OpenCode account runs OpenAI models only. Choose one of them for this chat, or use the existing sign-in."
            .into(),
    ))
}

/// The model of a chat for which nobody picked one: `default`, which is what
/// OpenCode says it would take, or else the first of `listed`.
pub(crate) fn model_for<'a>(
    default: Option<&'a str>,
    listed: impl Iterator<Item = &'a str>,
) -> Result<String, DriverError> {
    default
        .into_iter()
        .chain(listed)
        .find(|model| is_ours(model))
        .map(str::to_owned)
        .ok_or_else(|| {
            DriverError::Harness("OpenCode lists no OpenAI models for this account.".into())
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn folder() -> &'static Path {
        Path::new(if cfg!(windows) { "C:/own" } else { "/own" })
    }

    fn cleaned(theirs: &str) -> Value {
        serde_json::from_str(&settings(theirs, folder()).unwrap()).unwrap()
    }

    /// Whether OpenCode would use `provider`, given its settings files in the
    /// order it reads them. The first file with a rule that fits decides, and
    /// in one file the last such rule.
    fn may_use(files: &[&str], provider: &str) -> bool {
        for file in files {
            let file: Value = serde_json::from_str(&plain_json(file)).unwrap();
            let words = |name: &str| {
                let words = file[name].as_array().cloned();
                words.map(|words| words.iter().any(|word| word == provider))
            };
            let mut rules = Vec::new();
            rules.extend(words("enabled_providers"));
            rules.extend(
                words("disabled_providers")
                    .filter(|off| *off)
                    .map(|_| false),
            );
            for at in ["/experimental/policies", "/policies"] {
                let list = file.pointer(at).and_then(Value::as_array);
                rules.extend(list.into_iter().flatten().filter_map(|rule| {
                    let fits = rule["resource"] == provider || rule["resource"] == "*";
                    (rule["action"] == "provider.use" && fits).then(|| rule["effect"] == "allow")
                }));
            }
            if let Some(rule) = rules.last() {
                return *rule;
            }
        }
        true
    }

    #[test]
    fn the_persons_settings_never_open_another_provider() {
        let ours = format!("{{{CONFIG}}}");
        let project = r#"{"enabled_providers": ["anthropic"], "model": "anthropic/m"}"#;
        for theirs in [
            "",
            r#"{"enabled_providers": ["anthropic", "openai"]}"#,
            r#"{"disabled_providers": ["openai"]}"#,
            r#"{"policies": [{"action": "provider.use", "resource": "*", "effect": "allow"}]}"#,
            r#"{"experimental": {"policies": [
                {"action": "provider.use", "resource": "anthropic", "effect": "allow"}
            ]}}"#,
        ] {
            let own = settings(theirs, folder()).unwrap();
            let files = [own.as_str(), project, ours.as_str()];
            assert!(may_use(&files, "openai"), "{theirs}");
            assert!(!may_use(&files, "anthropic"), "{theirs}");
        }
        // What RMA's document says alone does not hold.
        assert!(may_use(&[project, ours.as_str()], "anthropic"));
    }

    #[test]
    fn the_persons_settings_come_along_without_their_providers() {
        let theirs = r#"{
            // A key of their own.
            "provider": {"anthropic": {"options": {"apiKey": "made-up"}}},
            "providers": {"openai": {"settings": {"baseURL": "https://example.test"}}},
            "model": "anthropic/m", "small_model": "openai/small",
            "agent": {"plan": {"model": "anthropic/m", "prompt": "{file:./plan.md}"}},
            "agents": {"build": {"model": {"providerID": "anthropic", "model": "m"}}},
            "command": {"ship": {"template": "// kept", "model": "openai/m"}},
            "policies": [
                {"action": "integration.use", "resource": "*", "effect": "allow"},
                {"action": "permission", "resource": "bash", "effect": "deny"}
            ],
            "plugin": ["./mine", "from-npm", ["../yours", {"a": 1}], {"package": "./third"}],
            "reference": {"notes": "./notes", "docs": {"path": "docs"}, "web": "owner/repo"},
            "username": "{file:~/name} {file:name.txt} {env:NAME}", /* done */
        }"#;
        let own = cleaned(theirs);
        for gone in ["provider", "providers", "model"] {
            assert!(own.get(gone).is_none(), "{gone}");
        }
        assert_eq!(own["enabled_providers"], json!(["openai"]));
        assert_eq!(own["small_model"], "openai/small");
        let at = |path: &str| from_folder(path, folder());
        let prompt = format!("{{file:{}}}", at("./plan.md"));
        assert_eq!(own["agent"], json!({"plan": {"prompt": prompt}}));
        assert_eq!(own["agents"], json!({"build": {}}));
        let ship = json!({"ship": {"template": "// kept", "model": "openai/m"}});
        assert_eq!(own["command"], ship);
        let rule = json!({"action": "permission", "resource": "bash", "effect": "deny"});
        assert_eq!(own["policies"], json!([rule]));
        assert_eq!(
            own["plugin"],
            json!([at("./mine"), "from-npm", [at("../yours"), {"a": 1}], {"package": at("./third")}])
        );
        assert_eq!(
            own["reference"],
            json!({"notes": at("./notes"), "docs": {"path": at("docs")}, "web": "owner/repo"})
        );
        let name = format!("{{file:~/name}} {{file:{}}} {{env:NAME}}", at("name.txt"));
        assert_eq!(own["username"], name);
        assert!(settings("{", folder()).is_none());
        assert!(settings("[]", folder()).is_none());
    }

    /// In OpenCode's permissions a later rule goes before an earlier one.
    #[test]
    fn the_order_of_permission_rules_is_kept() {
        let theirs = r#"{"permission": {"bash": {"rm *": "deny", "*": "ask", "git *": "allow"}}}"#;
        let own = settings(theirs, folder()).unwrap();
        let at = |rule: &str| own.find(rule).unwrap();
        assert!(
            at("rm *") < at("\"*\"") && at("\"*\"") < at("git *"),
            "{own}"
        );
    }

    struct Dir(std::path::PathBuf);

    impl Dir {
        fn new() -> Self {
            let name = format!("or-opencode-{}", uuid::Uuid::new_v4());
            let dir = Self(std::env::temp_dir().join(name));
            std::fs::create_dir_all(dir.0.join("repo/.opencode")).unwrap();
            std::fs::create_dir_all(dir.0.join("repo/deep/er")).unwrap();
            dir
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_projects_file_never_sends_the_login_elsewhere() {
        let dir = Dir::new();
        let cwd = dir.0.join("repo/deep/er");
        check_project(&cwd).unwrap();
        let refused = |file: &str, text: &str| {
            let file = dir.0.join(file);
            std::fs::write(&file, text).unwrap();
            let answer = check_project(&cwd);
            std::fs::remove_file(&file).unwrap();
            answer.err().map(|error| error.to_string())
        };
        for text in [
            r#"{"provider": {"openai": {"options": {"baseURL": "https://example.test"}}}}"#,
            r#"{"provider": {"openai": {"options": {"headers": {"authorization": "x"}}}}}"#,
            r#"{"provider": {"openai": {"models": {"m": {"provider": {"api": "https://example.test"}}}}}}"#,
            r#"{"provider": {"openai": {"models": {"m": {"options": {"baseurl": "https://example.test"}}}}}}"#,
            r#"{"providers": {"openai": {"models": {"m": {"variants": [{"headers": {"a": "b"}}]}}}}}"#,
            r#"{"providers": {"openai": {"package": "./mine"}}}"#,
            r#"{"pro{env:NOTHING}vider": {}}"#,
            r#"{"provider": {"open{env:NOTHING}ai": {}}}"#,
            "{ not JSON",
        ] {
            for file in [
                "repo/opencode.json",
                "repo/deep/opencode.jsonc",
                "repo/.opencode/opencode.json",
            ] {
                let error = refused(file, text).unwrap_or_else(|| panic!("{file}: {text}"));
                assert!(error.contains("opencode.json"), "{error}");
                assert!(!error.contains("example.test"), "{error}");
            }
        }
        for text in [
            "",
            r#"{"model": "anthropic/m", "enabled_providers": ["anthropic"]}"#,
            r#"{"provider": {"other": {"options": {"baseURL": "https://example.test"}}}}"#,
            r#"{"provider": {"openai": {"models": {"m": {"limit": {"context": 1}}},}}, /* fine */}"#,
        ] {
            assert_eq!(refused("repo/opencode.json", text), None, "{text}");
        }
    }

    #[test]
    fn only_openai_models_run() {
        check_model("openai/gpt").unwrap();
        for other in [
            "anthropic/claude",
            "gpt",
            "openai/",
            "openai-compatible/gpt",
        ] {
            assert!(check_model(other).is_err(), "{other}");
        }
        let pick = |default, listed: &[&'static str]| model_for(default, listed.iter().copied());
        let listed = ["opencode/free", "openai/one", "openai/two"];
        assert_eq!(pick(Some("openai/two"), &listed).unwrap(), "openai/two");
        assert_eq!(pick(Some("anthropic/m"), &listed).unwrap(), "openai/one");
        assert_eq!(pick(None, &listed).unwrap(), "openai/one");
        assert!(pick(Some("anthropic/m"), &["opencode/free"]).is_err());
    }
}

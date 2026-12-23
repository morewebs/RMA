//! The OpenRemote part of a plugin's manifest beyond its name, powers and
//! harness block: what it runs (`entry`) and what it adds to OpenRemote
//! (`contributes`: agent tools, composer inputs, views, settings, hooks,
//! actions, a start with the daemon), the addresses it is held to (`hosts`)
//! and whether it asks to hear chats in an App's own terminal.
//! Everything is checked when the plugin is read for review, so the review
//! shows exactly what the plugin declares and nothing it declares goes
//! unseen: a kind of contribution this OpenRemote doesn't know is refused
//! rather than ignored.
//!
//! Every path a manifest names - its program, its module, a view's page, a
//! composer button's page - is a file inside the plugin's own folder,
//! checked after every link is followed (`confined`). A harness is not a
//! contribution here: main's `harness` block (plugins.rs) stays the one
//! place a plugin declares its driver.

use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;
use std::path::{Path, PathBuf};

use axum::http::Uri;
use openremote_core::{
    ComposerInputContribution, PluginAction, PluginContributions, PluginPower, PluginRuntime,
    SettingField, SettingKind, ShowWhen, ToolContribution, ViewContribution,
};
use serde::Serialize;
use serde_json::{Map, Value};

use super::wasm::is_public;
use crate::plugins::{PluginError, relative_inside};

/// The placeholder a process plugin's command and arguments may use for
/// its own folder.
pub const ROOT_VAR: &str = "${OPENREMOTE_PLUGIN_ROOT}";

/// The MCP server name a chat's agent reaches plugin tools under (the
/// per-chat `openremote` server), and the longest full tool name a
/// harness takes (`mcp__<server>__<tool>`; OpenAI's and Anthropic's
/// function names stop at 64).
const MCP_SERVER: &str = "openremote";
const MAX_FULL_TOOL_NAME: usize = 64;

/// What one plugin may add to every request of every chat it reaches: its
/// agent tools' definitions are sent with each one, so their count, each
/// description and each input schema are capped.
const MAX_TOOLS: usize = 16;
const MAX_TOOL_DESCRIPTION: usize = 1024;
const MAX_TOOL_SCHEMA: usize = 4096;

/// The places a plugin's view can show.
pub const VIEW_PLACES: &[&str] = &["sidebar", "machines", "settings"];

const CONTRIBUTION_KINDS: &[&str] = &[
    "tools",
    "composer_inputs",
    "views",
    "settings",
    "hooks",
    "start",
    "actions",
];

/// The moments of a chat a plugin may ask to hear of.
pub const TURN_START: &str = "turn_start";
pub const TURN_END: &str = "turn_end";
pub const SESSION_START: &str = "session_start";
pub const TOOL_START: &str = "tool_start";
pub const TOOL_END: &str = "tool_end";
pub const CHAT_DELETED: &str = "chat_deleted";
pub const CHAT_REWOUND: &str = "chat_rewound";
/// These three name no moment of their own: they add a kind of input to
/// what `turn_start` and `turn_end` tell.
pub const TURN_COMMAND: &str = "turn_command";
pub const TURN_STEER: &str = "turn_steer";
pub const TURN_ANSWER: &str = "turn_answer";
pub const TURN_KINDS: [&str; 3] = [TURN_COMMAND, TURN_STEER, TURN_ANSWER];
const HOOKS: [&str; 10] = [
    TURN_START,
    TURN_END,
    SESSION_START,
    TOOL_START,
    TOOL_END,
    CHAT_DELETED,
    CHAT_REWOUND,
    TURN_COMMAND,
    TURN_STEER,
    TURN_ANSWER,
];

/// The one word `contributes.start` takes.
pub const START_BOOT: &str = "boot";

const MAX_ACTIONS: usize = 8;
const MAX_HOSTS: usize = 16;

/// What a plugin runs: a file in its folder, or a program in its folder
/// with arguments.
#[derive(Clone, Serialize, Debug, PartialEq, Eq)]
#[serde(untagged)]
pub enum Entry {
    /// A WASM module, a page, or a program run as it is - a path inside
    /// the plugin's folder.
    File(String),
    /// A program in the plugin's folder and its arguments, with a
    /// per-system override where the plugin ships one (`windows`, `macos`,
    /// `linux`).
    Command {
        command: String,
        args: Vec<String>,
        #[serde(skip_serializing_if = "BTreeMap::is_empty")]
        per_system: BTreeMap<String, (String, Vec<String>)>,
    },
}

impl Entry {
    /// The command line in a line, as the review shows it.
    pub fn describe(&self) -> String {
        match self {
            Entry::File(path) => path.clone(),
            Entry::Command { .. } => {
                let (command, args) = self.for_this_system();
                std::iter::once(command)
                    .chain(args)
                    .map(|part| {
                        if part.contains(' ') {
                            format!("\"{part}\"")
                        } else {
                            part
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(" ")
            }
        }
    }

    /// The program and arguments this system runs, before the plugin's
    /// folder is put in for `${OPENREMOTE_PLUGIN_ROOT}`.
    pub fn for_this_system(&self) -> (String, Vec<String>) {
        match self {
            Entry::File(path) => (path.clone(), Vec::new()),
            Entry::Command {
                command,
                args,
                per_system,
            } => per_system
                .get(this_system())
                .cloned()
                .unwrap_or_else(|| (command.clone(), args.clone())),
        }
    }

    /// The program to start and its arguments, resolved against the
    /// plugin's folder: the program is a file inside it (checked after
    /// every link is followed), and `${OPENREMOTE_PLUGIN_ROOT}` in an
    /// argument becomes the folder.
    pub fn resolve(&self, root: &Path) -> Result<(PathBuf, Vec<String>), String> {
        let (command, args) = self.for_this_system();
        let program = confined(root, &program_path(&command), "its program")?;
        let root_text = root.to_string_lossy();
        Ok((
            program,
            args.iter()
                .map(|a| a.replace(ROOT_VAR, &root_text))
                .collect(),
        ))
    }
}

/// The program's path inside the folder, as the manifest writes it: with
/// or without `${OPENREMOTE_PLUGIN_ROOT}/` in front.
fn program_path(command: &str) -> String {
    command
        .strip_prefix(ROOT_VAR)
        .map(|rest| rest.trim_start_matches(['/', '\\']))
        .unwrap_or(command)
        .trim_start_matches("./")
        .to_string()
}

/// The word for this operating system in an entry's overrides.
pub fn this_system() -> &'static str {
    if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    }
}

/// A file a plugin names, confined to its folder: a relative path with
/// forward slashes and no `..`, that is a file, and that is still inside
/// the folder after every link is followed - so neither a `..` nor a link
/// that points elsewhere lets a plugin name a file outside itself. Answers
/// the file's real path.
pub fn confined(dir: &Path, path: &str, what: &str) -> Result<PathBuf, String> {
    let trimmed = path.trim_start_matches("./");
    if !relative_inside(trimmed) {
        return Err(format!(
            "{what} '{path}' must be a path inside the plugin's folder (forward slashes, no ..)"
        ));
    }
    let missing = || format!("{what} '{path}' is not in the plugin");
    let root = dir.canonicalize().map_err(|_| missing())?;
    let target = dir.join(trimmed).canonicalize().map_err(|_| missing())?;
    if !target.starts_with(&root) {
        return Err(format!("{what} '{path}' leads outside the plugin's folder"));
    }
    if !target.is_file() {
        return Err(missing());
    }
    Ok(target)
}

/// The checked OpenRemote part of a manifest.
#[derive(Debug, Default)]
pub struct Section {
    pub entry: Option<Entry>,
    /// Everything under `contributes`. `harnesses` is left empty here: the
    /// caller fills it from the manifest's harness block.
    pub contributes: PluginContributions,
    /// The addresses its requests are held to, when it names any.
    pub hosts: Option<Vec<String>>,
    pub terminal_chats: bool,
    /// Powers its contributions need, which it gets without naming them
    /// (and which the review shows like any other).
    pub implied: Vec<PluginPower>,
}

fn invalid(message: impl Into<String>) -> PluginError {
    PluginError::Invalid(message.into())
}

/// Lowercase words and dashes, a letter first.
fn kebab(s: &str, max: usize) -> bool {
    !s.is_empty()
        && s.len() <= max
        && s.starts_with(|c: char| c.is_ascii_lowercase())
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// Lowercase words and underscores, a letter first.
fn snake(s: &str, max: usize) -> bool {
    !s.is_empty()
        && s.len() <= max
        && s.starts_with(|c: char| c.is_ascii_lowercase())
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

fn inside_file(dir: &Path, path: &str, what: &str) -> Result<(), PluginError> {
    confined(dir, path, what).map(|_| ()).map_err(invalid)
}

/// The full name a chat's agent calls a plugin tool by.
pub fn agent_tool_name(plugin: &str, tool: &str) -> String {
    format!("{plugin}__{tool}")
}

/// The name in a chat of `harness`. Grok joins server and tool with `__` and
/// drops a tool that has one of its own; no built-in tool has a `-`.
pub fn tool_name_for(harness: &str, plugin: &str, tool: &str) -> String {
    if harness == "grok" {
        format!("{plugin}-{tool}")
    } else {
        agent_tool_name(plugin, tool)
    }
}

/// Read and check what openremote.json says beyond its name, powers and
/// harness. `name` is the plugin's name.
pub fn read_section(
    raw: &Value,
    dir: &Path,
    name: &str,
    runtime: PluginRuntime,
) -> Result<Section, PluginError> {
    let contributes = read_contributes(raw.get("contributes"), dir, name, runtime)?;
    // What runs a plugin's contributions: a process plugin's program
    // answers its tools, its views' requests, its hooks and its actions; a
    // wasm plugin's module answers its tools and hooks; a js plugin's page
    // answers its hooks. A plugin that contributes none of those runs
    // nothing, and may name no entry (a harness plugin's driver is its
    // harness block's).
    let runs = match runtime {
        PluginRuntime::Process => {
            !(contributes.tools.is_empty()
                && contributes.views.is_empty()
                && contributes.composer_inputs.is_empty()
                && contributes.hooks.is_empty()
                && contributes.actions.is_empty()
                && contributes.start.is_none())
        }
        PluginRuntime::Wasm => !(contributes.tools.is_empty() && contributes.hooks.is_empty()),
        PluginRuntime::Js => !contributes.hooks.is_empty(),
        PluginRuntime::Content => false,
    };
    let entry = read_entry(raw.get("entry"), dir, runtime, runs)?;
    let hosts = read_hosts(raw.get("hosts"), runtime)?;
    let terminal_chats = match raw.get("terminal_chats") {
        None => false,
        Some(value) => value
            .as_bool()
            .ok_or_else(|| invalid("terminal_chats must be true or false"))?,
    };
    if terminal_chats && contributes.hooks.is_empty() && contributes.tools.is_empty() {
        return Err(invalid(
            "terminal_chats lets a plugin's hooks and tools reach chats in an App's own terminal, and this plugin has neither",
        ));
    }
    let mut implied = Vec::new();
    if !contributes.tools.is_empty() {
        implied.push(PluginPower::AgentTools);
    }
    // A hook is handed what was said, so the review says it reads chats.
    if !contributes.hooks.is_empty() {
        implied.push(PluginPower::ReadChats);
    }
    if hosts.as_ref().is_some_and(|hosts| !hosts.is_empty()) {
        implied.push(PluginPower::Network);
    }
    Ok(Section {
        entry,
        contributes,
        hosts,
        terminal_chats,
        implied,
    })
}

/// The addresses a wasm or js plugin says it will ask. A program reaches
/// what it likes, so a list from one would promise what nothing keeps.
fn read_hosts(
    raw: Option<&Value>,
    runtime: PluginRuntime,
) -> Result<Option<Vec<String>>, PluginError> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    if !matches!(runtime, PluginRuntime::Wasm | PluginRuntime::Js) {
        return Err(invalid(
            "hosts limits what a wasm or js plugin's requests reach; no other plugin takes it",
        ));
    }
    let hosts: Vec<String> = raw
        .as_array()
        .and_then(|items| {
            items
                .iter()
                .map(|item| item.as_str().map(String::from))
                .collect()
        })
        .ok_or_else(|| invalid("hosts must be a list of addresses"))?;
    if hosts.len() > MAX_HOSTS {
        return Err(invalid(format!(
            "hosts names {} addresses; at most {MAX_HOSTS}",
            hosts.len()
        )));
    }
    for host in &hosts {
        check_host(host).map_err(|why| invalid(format!("the address '{host}' in hosts {why}")))?;
    }
    unique(hosts.iter().map(String::as_str), "hosts")?;
    Ok(Some(hosts))
}

fn check_host(base: &str) -> Result<(), &'static str> {
    const PLAIN: &str =
        "must be a plain http or https address, like https://api.example.com/v1, with no wildcard";
    if base.contains(['*', '@', '?', '#', '\\']) {
        return Err(PLAIN);
    }
    let uri: Uri = base.parse().map_err(|_| PLAIN)?;
    let (Some("http" | "https"), Some(host)) = (uri.scheme_str(), uri.host()) else {
        return Err(PLAIN);
    };
    // `127.1` and `0x7f.1` are 127.0.0.1 to a client: a host is taken only
    // as a client would write it back, so the review shows where it goes.
    if !reqwest::Url::parse(base).is_ok_and(|u| u.host_str() == Some(host)) {
        return Err("must write its host out in full, in lowercase");
    }
    let path = uri.path().to_ascii_lowercase();
    if path.contains("%2e") || path.split('/').any(|part| matches!(part, "." | "..")) {
        return Err("must not have . or .. in its path");
    }
    if is_loopback(&uri) {
        return match uri.port_u16() {
            Some(_) => Ok(()),
            None => Err("is on this computer, so it must name its port"),
        };
    }
    if host.ends_with(".localhost") || host == "localhost." {
        return Err("must be written localhost");
    }
    let ip = host.trim_matches(['[', ']']).parse::<IpAddr>();
    if ip.is_ok_and(|ip| !is_public(&ip)) {
        return Err(
            "is on a private network: only the user can give a plugin such an address, in a text setting",
        );
    }
    Ok(())
}

/// Whether an address is this computer, in one of the three spellings
/// `hosts` takes.
fn is_loopback(uri: &Uri) -> bool {
    matches!(uri.host(), Some("localhost" | "127.0.0.1" | "[::1]"))
}

/// `is_loopback` of an address as `hosts` keeps it.
pub fn on_this_computer(base: &str) -> bool {
    base.parse::<Uri>().is_ok_and(|uri| is_loopback(&uri))
}

fn read_entry(
    raw: Option<&Value>,
    dir: &Path,
    runtime: PluginRuntime,
    runs: bool,
) -> Result<Option<Entry>, PluginError> {
    let Some(raw) = raw.filter(|v| !v.is_null()) else {
        return match runtime {
            PluginRuntime::Process if runs => Err(invalid(
                "openremote.json names no entry: a process plugin names the program that runs what it contributes",
            )),
            PluginRuntime::Wasm if runs => Err(invalid(
                "openremote.json names no entry: a wasm plugin names the .wasm module that runs its tools and hooks",
            )),
            PluginRuntime::Js if runs => Err(invalid(
                "openremote.json names no entry: a js plugin names the page that answers its hooks",
            )),
            _ => Ok(None),
        };
    };
    if runtime == PluginRuntime::Content {
        return Err(invalid(
            "a content plugin runs nothing of its own, so it names no entry",
        ));
    }
    let entry = match raw {
        Value::String(path) => {
            inside_file(dir, path, "its entry")?;
            Entry::File(path.trim_start_matches("./").to_string())
        }
        Value::Object(fields) => {
            if runtime != PluginRuntime::Process {
                return Err(invalid(
                    "only a process plugin's entry is a command; a wasm or js plugin's entry is a file in its folder",
                ));
            }
            let command_of = |v: &Value, at: &str| -> Result<(String, Vec<String>), PluginError> {
                let command = v
                    .get("command")
                    .and_then(Value::as_str)
                    .filter(|c| !c.trim().is_empty())
                    .ok_or_else(|| invalid(format!("{at} names no command")))?
                    .to_string();
                let args = match v.get("args") {
                    None | Some(Value::Null) => Vec::new(),
                    Some(Value::Array(items)) => items
                        .iter()
                        .map(|a| {
                            a.as_str()
                                .map(String::from)
                                .ok_or_else(|| invalid(format!("{at}'s args must be strings")))
                        })
                        .collect::<Result<_, _>>()?,
                    Some(_) => return Err(invalid(format!("{at}'s args must be a list"))),
                };
                Ok((command, args))
            };
            for key in fields.keys() {
                if !matches!(
                    key.as_str(),
                    "command" | "args" | "windows" | "macos" | "linux"
                ) {
                    return Err(invalid(format!(
                        "its entry has '{key}'; an entry takes command, args, and per-system windows, macos or linux"
                    )));
                }
            }
            let (command, args) = command_of(raw, "its entry")?;
            let mut per_system = BTreeMap::new();
            for system in ["windows", "macos", "linux"] {
                if let Some(v) = fields.get(system) {
                    per_system.insert(
                        system.to_string(),
                        command_of(v, &format!("its entry for {system}"))?,
                    );
                }
            }
            let entry = Entry::Command {
                command,
                args,
                per_system,
            };
            // A plugin runs programs from its own folder, as a harness
            // driver does: the program for this system must be a file
            // there. One on PATH (node, python) is not the plugin's.
            let (command, _) = entry.for_this_system();
            confined(dir, &program_path(&command), "its program").map_err(|why| {
                invalid(format!(
                    "{why}; a process plugin runs a program from its own folder"
                ))
            })?;
            entry
        }
        _ => {
            return Err(invalid(
                "its entry is a path in its folder, or {\"command\": ..., \"args\": [...]}",
            ));
        }
    };
    if runtime == PluginRuntime::Wasm
        && !matches!(&entry, Entry::File(path) if path.ends_with(".wasm"))
    {
        return Err(invalid("a wasm plugin's entry is its .wasm module"));
    }
    Ok(Some(entry))
}

/// A list under `contributes`, read item by item so a mistake names its
/// place.
fn list<T: serde::de::DeserializeOwned>(raw: &Value, kind: &str) -> Result<Vec<T>, PluginError> {
    let Some(items) = raw.as_array() else {
        return Err(invalid(format!("contributes.{kind} must be a list")));
    };
    items
        .iter()
        .enumerate()
        .map(|(i, item)| {
            serde_json::from_value(item.clone())
                .map_err(|e| invalid(format!("contributes.{kind}[{i}] is not valid: {e}")))
        })
        .collect()
}

fn read_contributes(
    raw: Option<&Value>,
    dir: &Path,
    name: &str,
    runtime: PluginRuntime,
) -> Result<PluginContributions, PluginError> {
    let Some(raw) = raw.filter(|v| !v.is_null()) else {
        return Ok(PluginContributions::default());
    };
    let Some(fields) = raw.as_object() else {
        return Err(invalid("contributes must be an object"));
    };
    for key in fields.keys() {
        if key == "harnesses" {
            return Err(invalid(
                "contributes.harnesses is not read: a plugin declares its harness in openremote.json's harness block",
            ));
        }
        if !CONTRIBUTION_KINDS.contains(&key.as_str()) {
            return Err(invalid(format!(
                "contributes.{key} is not something this OpenRemote knows; it takes {}",
                CONTRIBUTION_KINDS.join(", ")
            )));
        }
    }
    let mut out = PluginContributions::default();
    if let Some(raw) = fields.get("tools") {
        out.tools = list(raw, "tools")?;
    }
    if let Some(raw) = fields.get("composer_inputs") {
        out.composer_inputs = list(raw, "composer_inputs")?;
    }
    if let Some(raw) = fields.get("views") {
        out.views = list(raw, "views")?;
    }
    if let Some(raw) = fields.get("settings") {
        out.settings = list(&options_as_objects(raw), "settings")?;
    }
    check_tools(&out.tools, name, runtime)?;
    check_composer_inputs(&out.composer_inputs, dir, runtime)?;
    check_views(&out.views, dir)?;
    check_settings(&out.settings)?;
    if let Some(raw) = fields.get("hooks") {
        out.hooks = list(raw, "hooks")?;
    }
    check_hooks(&out.hooks, runtime)?;
    if let Some(raw) = fields.get("start") {
        if raw.as_str() != Some(START_BOOT) {
            return Err(invalid(format!(
                "contributes.start takes one word, \"{START_BOOT}\""
            )));
        }
        out.start = Some(START_BOOT.into());
    }
    if let Some(raw) = fields.get("actions") {
        out.actions = list(raw, "actions")?;
    }
    if runtime != PluginRuntime::Process && (out.start.is_some() || !out.actions.is_empty()) {
        return Err(invalid(
            "contributes.start and contributes.actions are a program's: only a process plugin takes them",
        ));
    }
    check_actions(&out.actions, &out.settings)?;
    Ok(out)
}

fn check_actions(actions: &[PluginAction], settings: &[SettingField]) -> Result<(), PluginError> {
    if actions.len() > MAX_ACTIONS {
        return Err(invalid(format!(
            "the plugin has {} actions; at most {MAX_ACTIONS}",
            actions.len()
        )));
    }
    unique(actions.iter().map(|a| a.id.as_str()), "actions")?;
    for a in actions {
        if !snake(&a.id, 48) {
            return Err(invalid(format!(
                "the action id '{}' must be lowercase letters, digits and underscores, a letter first",
                a.id
            )));
        }
        if a.label.trim().is_empty() || a.label.chars().count() > 40 {
            return Err(invalid(format!(
                "the action '{}' needs a label of up to 40 characters",
                a.id
            )));
        }
        for (what, text) in [("help", &a.help), ("confirm", &a.confirm)] {
            if text.as_ref().is_some_and(|t| t.chars().count() > 300) {
                return Err(invalid(format!(
                    "the action '{}''s {what} is longer than 300 characters",
                    a.id
                )));
            }
        }
        if let Some(when) = &a.show_when {
            check_show_when(when, settings, &format!("the action '{}'", a.id))?;
        }
    }
    Ok(())
}

/// What shows a setting or an action is one choice or switch that is itself
/// always shown, with a value it can have.
fn check_show_when(
    when: &ShowWhen,
    settings: &[SettingField],
    what: &str,
) -> Result<(), PluginError> {
    let Some(on) = settings
        .iter()
        .find(|f| f.key == when.key && matches!(f.kind, SettingKind::Enum | SettingKind::Boolean))
    else {
        return Err(invalid(format!(
            "{what}'s show_when names '{}', which is not one of the plugin's enum or boolean settings",
            when.key
        )));
    };
    if on.show_when.is_some() {
        return Err(invalid(format!(
            "{what}'s show_when names '{}', which has a show_when of its own",
            when.key
        )));
    }
    if when.values.is_empty() {
        return Err(invalid(format!("{what}'s show_when lists no value")));
    }
    for value in &when.values {
        check_value(on, value).map_err(|why| {
            invalid(format!(
                "{what}'s show_when lists a value '{}' can't have: it {why}",
                when.key
            ))
        })?;
    }
    Ok(())
}

/// Whether what carries this `show_when` shows, given the saved values.
pub fn shown(
    when: Option<&ShowWhen>,
    settings: &[SettingField],
    stored: &Map<String, Value>,
) -> bool {
    when.is_none_or(|when| {
        let on = settings.iter().find(|f| f.key == when.key);
        stored
            .get(&when.key)
            .filter(|v| !v.is_null())
            .or(on.and_then(|f| f.default.as_ref()))
            .is_some_and(|value| when.values.contains(value))
    })
}

fn check_hooks(hooks: &[String], runtime: PluginRuntime) -> Result<(), PluginError> {
    if !hooks.is_empty() && runtime == PluginRuntime::Content {
        return Err(invalid(
            "a content plugin runs nothing of its own, so it can't declare contributes.hooks",
        ));
    }
    for hook in hooks {
        if !HOOKS.contains(&hook.as_str()) {
            return Err(invalid(format!(
                "contributes.hooks names '{hook}'; it takes {}",
                HOOKS.join(", ")
            )));
        }
    }
    let has = |hook: &str| hooks.iter().any(|h| h == hook);
    if let Some(kind) = TURN_KINDS.into_iter().find(|kind| has(kind)) {
        if !has(TURN_START) && !has(TURN_END) {
            return Err(invalid(format!(
                "contributes.hooks names '{kind}', which adds to turn_start and turn_end: name one of them too"
            )));
        }
    }
    unique(hooks.iter().map(String::as_str), "hooks")
}

/// An enum's options may be plain strings: each is its own label.
fn options_as_objects(raw: &Value) -> Value {
    let mut raw = raw.clone();
    if let Some(fields) = raw.as_array_mut() {
        for field in fields {
            if let Some(options) = field.get_mut("options").and_then(Value::as_array_mut) {
                for option in options.iter_mut() {
                    if let Some(word) = option.as_str().map(String::from) {
                        *option = serde_json::json!({"value": word, "label": word});
                    }
                }
            }
        }
    }
    raw
}

fn unique<'a>(ids: impl Iterator<Item = &'a str>, what: &str) -> Result<(), PluginError> {
    let mut seen = BTreeSet::new();
    for id in ids {
        if !seen.insert(id) {
            return Err(invalid(format!("two {what} are named '{id}'")));
        }
    }
    Ok(())
}

/// What a plugin's agent tools would add to every request of every chat it
/// reaches, checked when the user reviews an install: too many tools, or a
/// description or input schema too long, is refused with the reason. A
/// plugin installed before the caps keeps working (see `read_section`).
pub fn tool_budget(tools: &[ToolContribution]) -> Result<(), String> {
    if tools.len() > MAX_TOOLS {
        return Err(format!(
            "the plugin offers {} agent tools; at most {MAX_TOOLS}: every tool's definition is sent with every request of every chat it reaches",
            tools.len()
        ));
    }
    for t in tools {
        let described = t.description.chars().count();
        if described > MAX_TOOL_DESCRIPTION {
            return Err(format!(
                "the tool '{}''s description is {described} characters; at most {MAX_TOOL_DESCRIPTION} characters: it is sent with every request",
                t.name
            ));
        }
        let schema = serde_json::to_string(&t.input_schema).map_or(0, |s| s.len());
        if schema > MAX_TOOL_SCHEMA {
            return Err(format!(
                "the tool '{}''s input_schema is {schema} bytes; at most {MAX_TOOL_SCHEMA} bytes: it is sent with every request",
                t.name
            ));
        }
    }
    Ok(())
}

fn check_tools(
    tools: &[ToolContribution],
    plugin: &str,
    runtime: PluginRuntime,
) -> Result<(), PluginError> {
    if tools.is_empty() {
        return Ok(());
    }
    if !matches!(runtime, PluginRuntime::Process | PluginRuntime::Wasm) {
        return Err(invalid(
            "agent tools run in a program or a WebAssembly module: only a process or wasm plugin can offer them",
        ));
    }
    unique(tools.iter().map(|t| t.name.as_str()), "tools")?;
    for t in tools {
        if !snake(&t.name, 48) {
            return Err(invalid(format!(
                "the tool name '{}' must be lowercase letters, digits and underscores, a letter first",
                t.name
            )));
        }
        let full = format!("mcp__{MCP_SERVER}__{}", agent_tool_name(plugin, &t.name));
        if full.len() > MAX_FULL_TOOL_NAME {
            return Err(invalid(format!(
                "an agent calls this tool {full}, longer than the {MAX_FULL_TOOL_NAME} characters harnesses take: shorten the plugin's or the tool's name"
            )));
        }
        if t.description.trim().is_empty() {
            return Err(invalid(format!(
                "the tool '{}' needs a description: it is how an agent knows when to call it",
                t.name
            )));
        }
        if t.input_schema.get("type").and_then(Value::as_str) != Some("object") {
            return Err(invalid(format!(
                "the tool '{}''s input_schema must be a JSON Schema of \"type\": \"object\"",
                t.name
            )));
        }
        if t.timeout_secs.is_some_and(|s| !(1..=600).contains(&s)) {
            return Err(invalid(format!(
                "the tool '{}''s timeout_secs must be between 1 and 600",
                t.name
            )));
        }
    }
    Ok(())
}

fn check_icon(icon: &Option<String>, what: &str) -> Result<(), PluginError> {
    if let Some(icon) = icon {
        let ok = icon.starts_with(|c: char| c.is_ascii_alphabetic())
            && !icon.ends_with('-')
            && icon.len() <= 48
            && icon.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
        if !ok {
            return Err(invalid(format!(
                "{what}'s icon '{icon}' must be an icon's name, like Microphone or magic-wand"
            )));
        }
    }
    Ok(())
}

fn check_composer_inputs(
    inputs: &[ComposerInputContribution],
    dir: &Path,
    runtime: PluginRuntime,
) -> Result<(), PluginError> {
    unique(inputs.iter().map(|i| i.id.as_str()), "composer inputs")?;
    for input in inputs {
        if !kebab(&input.id, 32) {
            return Err(invalid(format!(
                "the composer input id '{}' must be lowercase letters, digits and dashes",
                input.id
            )));
        }
        if input.label.trim().is_empty() || input.label.len() > 40 {
            return Err(invalid(format!(
                "the composer input '{}' needs a label of up to 40 characters",
                input.id
            )));
        }
        check_icon(&input.icon, &format!("the composer input '{}'", input.id))?;
        match &input.entry {
            Some(entry) => inside_file(dir, entry, &format!("the composer input '{}'", input.id))?,
            // A js plugin's own entry answers its buttons; anyone else's
            // button needs a page to run.
            None if runtime != PluginRuntime::Js => {
                return Err(invalid(format!(
                    "the composer input '{}' names no entry: the page its button runs",
                    input.id
                )));
            }
            None => {}
        }
    }
    Ok(())
}

fn check_views(views: &[ViewContribution], dir: &Path) -> Result<(), PluginError> {
    unique(views.iter().map(|v| v.id.as_str()), "views")?;
    for view in views {
        if !kebab(&view.id, 32) {
            return Err(invalid(format!(
                "the view id '{}' must be lowercase letters, digits and dashes",
                view.id
            )));
        }
        if view.title.trim().is_empty() || view.title.len() > 48 {
            return Err(invalid(format!(
                "the view '{}' needs a title of up to 48 characters",
                view.id
            )));
        }
        if !VIEW_PLACES.contains(&view.place.as_str()) {
            return Err(invalid(format!(
                "the view '{}' shows in '{}'; a view's place is {}",
                view.id,
                view.place,
                VIEW_PLACES.join(", ")
            )));
        }
        check_icon(&view.icon, &format!("the view '{}'", view.id))?;
        inside_file(dir, &view.entry, &format!("the view '{}'", view.id))?;
    }
    Ok(())
}

fn check_settings(fields: &[SettingField]) -> Result<(), PluginError> {
    unique(fields.iter().map(|f| f.key.as_str()), "settings")?;
    for f in fields {
        if !snake(&f.key, 64) {
            return Err(invalid(format!(
                "the setting '{}' must be named in lowercase letters, digits and underscores",
                f.key
            )));
        }
        if f.label.trim().is_empty() {
            return Err(invalid(format!("the setting '{}' needs a label", f.key)));
        }
        if let (Some(min), Some(max)) = (f.min, f.max) {
            if min > max {
                return Err(invalid(format!(
                    "the setting '{}' has a min above its max",
                    f.key
                )));
            }
        }
        if f.kind == SettingKind::Enum {
            if f.options.is_empty() {
                return Err(invalid(format!(
                    "the setting '{}' is a choice with no options",
                    f.key
                )));
            }
            unique(f.options.iter().map(|o| o.value.as_str()), "options")?;
        } else if !f.options.is_empty() {
            return Err(invalid(format!(
                "the setting '{}' has options, which only a choice (enum) takes",
                f.key
            )));
        }
        if let Some(default) = &f.default {
            if f.kind == SettingKind::Secret {
                return Err(invalid(format!(
                    "the setting '{}' is a secret, which has no default",
                    f.key
                )));
            }
            check_value(f, default)
                .map_err(|why| invalid(format!("the setting '{}''s default {why}", f.key)))?;
        }
        // A secret's sendTo is the text setting that holds the one address
        // it may go to: anything else would be a guard that guards nothing.
        if let Some(to) = &f.send_to {
            if f.kind != SettingKind::Secret {
                return Err(invalid(format!(
                    "the setting '{}' has a sendTo, which only a secret takes",
                    f.key
                )));
            }
            if !fields
                .iter()
                .any(|o| &o.key == to && o.kind == SettingKind::String)
            {
                return Err(invalid(format!(
                    "the setting '{}''s sendTo must name one of the plugin's text settings",
                    f.key
                )));
            }
        }
        if let Some(when) = &f.show_when {
            check_show_when(when, fields, &format!("the setting '{}'", f.key))?;
        }
    }
    Ok(())
}

/// Whether a value fits a setting; the error says why not, in words that
/// follow the setting's name.
pub fn check_value(field: &SettingField, value: &Value) -> Result<(), String> {
    match field.kind {
        SettingKind::String | SettingKind::Secret => {
            let text = value.as_str().ok_or("must be text")?;
            if text.len() > 64 * 1024 {
                return Err("is too long".into());
            }
        }
        SettingKind::Boolean => {
            value.as_bool().ok_or("must be true or false")?;
        }
        SettingKind::Number => {
            let n = value.as_f64().ok_or("must be a number")?;
            if field.min.is_some_and(|min| n < min) || field.max.is_some_and(|max| n > max) {
                return Err(format!(
                    "must be between {} and {}",
                    field.min.map_or("any".into(), |m| m.to_string()),
                    field.max.map_or("any".into(), |m| m.to_string())
                ));
            }
        }
        SettingKind::Enum => {
            let word = value.as_str().ok_or("must be one of its options")?;
            if !field.options.iter().any(|o| o.value == word) {
                return Err(format!("'{word}' is not one of its options"));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn folder(files: &[&str]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for path in files {
            let p = dir.path().join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "x").unwrap();
        }
        dir
    }

    #[test]
    fn a_process_plugin_with_tools_views_and_settings_reads_whole() {
        let dir = folder(&["bin/plugin", "ui/hosts.html"]);
        let raw = json!({
            "entry": {"command": "${OPENREMOTE_PLUGIN_ROOT}/bin/plugin", "args": ["--root", "${OPENREMOTE_PLUGIN_ROOT}"]},
            "contributes": {
                "tools": [{"name": "run_command", "description": "Run it", "input_schema": {"type": "object"}}],
                "views": [{"id": "hosts", "title": "Hosts", "place": "machines", "entry": "ui/hosts.html"}],
                "settings": [
                    {"key": "token", "type": "secret", "label": "Token", "required": true},
                    {"key": "region", "type": "enum", "label": "Region", "options": ["eu", "us"], "default": "eu"}
                ]
            }
        });
        let section = read_section(&raw, dir.path(), "ssh", PluginRuntime::Process).unwrap();
        assert!(section.contributes.harnesses.is_empty());
        assert_eq!(section.contributes.tools[0].name, "run_command");
        assert_eq!(section.contributes.settings[1].options[1].label, "us");
        assert_eq!(section.implied, vec![PluginPower::AgentTools]);
        let (program, args) = section.entry.unwrap().resolve(dir.path()).unwrap();
        assert_eq!(
            program,
            dir.path().join("bin/plugin").canonicalize().unwrap()
        );
        assert_eq!(args[0], "--root");
        assert!(!args[1].contains("${"));
    }

    #[test]
    fn a_secrets_send_to_names_a_text_setting_and_only_a_secret_has_one() {
        let dir = folder(&["ui/page.html"]);
        let read = |settings: Value| {
            let raw = json!({"entry": "ui/page.html", "contributes": {"settings": settings}});
            read_section(&raw, dir.path(), "dictation", PluginRuntime::Js)
        };
        let address = json!({"key": "address", "type": "string", "label": "Address"});
        let fine = read(json!([
            address,
            {"key": "api_key", "type": "secret", "label": "Key", "sendTo": "address"}
        ]))
        .unwrap();
        assert_eq!(
            fine.contributes.settings[1].send_to.as_deref(),
            Some("address")
        );
        for (settings, words) in [
            (
                json!([{"key": "api_key", "type": "secret", "label": "Key", "sendTo": "nowhere"}]),
                "sendTo",
            ),
            (
                json!([address, {"key": "flag", "type": "boolean", "label": "F", "sendTo": "address"}]),
                "only a secret",
            ),
            (
                json!([
                    {"key": "on", "type": "boolean", "label": "On"},
                    {"key": "api_key", "type": "secret", "label": "Key", "sendTo": "on"}
                ]),
                "sendTo",
            ),
        ] {
            let err = read(settings.clone()).unwrap_err().to_string();
            assert!(err.contains(words), "{settings}: {err}");
        }
    }

    #[test]
    fn a_process_plugins_program_is_a_file_in_its_own_folder() {
        let dir = folder(&["plugin.js"]);
        let tools = json!({"tools": [{"name": "t", "description": "d"}]});
        for command in [
            "node",
            "/usr/bin/node",
            "../outside",
            "C:/Windows/system32/cmd.exe",
        ] {
            let raw =
                json!({"entry": {"command": command, "args": ["plugin.js"]}, "contributes": tools});
            let err = read_section(&raw, dir.path(), "p", PluginRuntime::Process)
                .unwrap_err()
                .to_string();
            assert!(err.contains("its program"), "{command}: {err}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_link_that_leads_out_of_the_folder_is_refused() {
        let outside = folder(&["secret.html", "prog"]);
        let dir = folder(&[]);
        std::os::unix::fs::symlink(
            outside.path().join("secret.html"),
            dir.path().join("view.html"),
        )
        .unwrap();
        std::os::unix::fs::symlink(outside.path(), dir.path().join("bin")).unwrap();
        let err = confined(dir.path(), "view.html", "the view").unwrap_err();
        assert!(err.contains("outside"), "{err}");
        let err = confined(dir.path(), "bin/prog", "its program").unwrap_err();
        assert!(err.contains("outside"), "{err}");
    }

    /// Windows: a directory junction (which needs no privilege to make)
    /// that leads out of the folder is refused like a link.
    #[cfg(windows)]
    #[test]
    fn a_junction_that_leads_out_of_the_folder_is_refused() {
        let outside = folder(&["prog.exe"]);
        let dir = folder(&[]);
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(dir.path().join("bin"))
            .arg(outside.path())
            .output()
            .is_ok_and(|o| o.status.success());
        assert!(made, "mklink /J could not make a junction");
        assert!(dir.path().join("bin/prog.exe").is_file());
        let err = confined(dir.path(), "bin/prog.exe", "its program").unwrap_err();
        assert!(err.contains("outside"), "{err}");
    }

    #[test]
    fn mistakes_are_named() {
        let dir = folder(&["tool.wasm"]);
        let cases = [
            (
                json!({"contributes": {"tools": [{"name": "t", "description": "d"}]}}),
                PluginRuntime::Wasm,
                "names no entry",
            ),
            (
                json!({"entry": "../x.wasm"}),
                PluginRuntime::Wasm,
                "inside the plugin",
            ),
            (
                json!({"entry": "tool.wasm", "contributes": {"widgets": []}}),
                PluginRuntime::Wasm,
                "contributes.widgets",
            ),
            (
                json!({"entry": "tool.wasm", "contributes": {"harnesses": [{"id": "x", "name": "X"}]}}),
                PluginRuntime::Wasm,
                "harness block",
            ),
            (
                json!({"entry": "tool.wasm", "contributes": {"tools": [{"name": "Bad", "description": "d"}]}}),
                PluginRuntime::Wasm,
                "lowercase",
            ),
            (
                json!({"entry": "tool.wasm", "contributes": {"settings": [{"key": "k", "type": "secret", "label": "K", "default": "x"}]}}),
                PluginRuntime::Wasm,
                "no default",
            ),
            (
                json!({"entry": "tool.wasm", "contributes": {"tools": [{"name": "a_tool_with_a_rather_long_name_indeed", "description": "d"}]}}),
                PluginRuntime::Wasm,
                "longer than",
            ),
            (
                json!({"entry": "tool.wasm", "contributes": {"views": [{"id": "v", "title": "V", "place": "sidebar", "entry": "../../etc/passwd"}]}}),
                PluginRuntime::Wasm,
                "inside the plugin",
            ),
            (
                json!({"contributes": {"tools": [{"name": "t", "description": "d"}]}}),
                PluginRuntime::Content,
                "only a process or wasm plugin",
            ),
        ];
        for (raw, runtime, says) in cases {
            let err = read_section(&raw, dir.path(), "a-plugin-with-a-long-name", runtime)
                .unwrap_err()
                .to_string();
            assert!(err.contains(says), "{raw}: {err}");
        }
    }

    /// What a plugin's tools add to every request is capped at install
    /// review; a plugin already installed reads and runs whatever it holds.
    #[test]
    fn the_tool_budget_is_checked_at_install_review_only() {
        let dir = folder(&["tool.wasm"]);
        let over = [
            (
                json!({"entry": "tool.wasm", "contributes": {"tools": [{"name": "t", "description": "d".repeat(1025)}]}}),
                "at most 1024 characters",
            ),
            (
                json!({"entry": "tool.wasm", "contributes": {"tools": [{"name": "t", "description": "d", "input_schema": {"type": "object", "description": "x".repeat(4100)}}]}}),
                "at most 4096 bytes",
            ),
            (
                json!({"entry": "tool.wasm", "contributes": {"tools": (0..17).map(|i| json!({"name": format!("t{i}"), "description": "d"})).collect::<Vec<_>>()}}),
                "at most 16",
            ),
        ];
        for (raw, says) in over {
            let section = read_section(&raw, dir.path(), "p", PluginRuntime::Wasm)
                .expect("an installed plugin still reads");
            let why = tool_budget(&section.contributes.tools).unwrap_err();
            assert!(why.contains(says), "{raw}: {why}");
        }
        let ok = json!({"entry": "tool.wasm", "contributes": {"tools": [{"name": "t", "description": "d"}]}});
        let section = read_section(&ok, dir.path(), "p", PluginRuntime::Wasm).unwrap();
        assert!(tool_budget(&section.contributes.tools).is_ok());
    }

    #[test]
    fn a_plugin_that_runs_nothing_names_no_entry() {
        let dir = folder(&[]);
        // A process plugin with only a harness (its driver is the harness
        // block's) or only settings runs nothing here.
        let raw =
            json!({"contributes": {"settings": [{"key": "k", "type": "string", "label": "K"}]}});
        let section = read_section(&raw, dir.path(), "p", PluginRuntime::Process).unwrap();
        assert!(section.entry.is_none());
        assert!(section.implied.is_empty());
    }

    #[test]
    fn a_plugin_that_sets_itself_up_reads_whole() {
        let dir = folder(&["bin/plugin"]);
        let raw = json!({
            "entry": "bin/plugin",
            "terminal_chats": true,
            "contributes": {
                "hooks": ["turn_start", "turn_end", "chat_deleted", "chat_rewound",
                          "turn_command", "turn_steer", "turn_answer"],
                "start": "boot",
                "actions": [
                    {"id": "install", "label": "Install",
                     "show_when": {"key": "server", "in": ["local"]}},
                    {"id": "delete_memory", "label": "Delete memory", "help": "All of it.",
                     "confirm": "Delete it all?", "danger": true}
                ],
                "settings": [
                    {"key": "server", "type": "enum", "label": "Server", "options": ["local", "cloud"]},
                    {"key": "api_key", "type": "secret", "label": "Key", "required": true,
                     "show_when": {"key": "server", "in": ["cloud"]}}
                ]
            }
        });
        let section = read_section(&raw, dir.path(), "memory", PluginRuntime::Process).unwrap();
        assert!(section.terminal_chats);
        assert_eq!(section.hosts, None);
        assert_eq!(section.implied, vec![PluginPower::ReadChats]);
        let c = section.contributes;
        assert_eq!(c.hooks.len(), 7);
        assert_eq!(c.start.as_deref(), Some(START_BOOT));
        assert!(!c.actions[0].danger && c.actions[1].danger);
        assert_eq!(c.actions[1].confirm.as_deref(), Some("Delete it all?"));

        let when = c.settings[1].show_when.as_ref();
        let saved = |server: &str| Map::from_iter([("server".to_string(), json!(server))]);
        assert!(!shown(when, &c.settings, &Map::new()), "nothing chosen yet");
        assert!(!shown(when, &c.settings, &saved("local")));
        assert!(shown(when, &c.settings, &saved("cloud")));
        assert!(shown(None, &c.settings, &Map::new()));
        // The default counts until the user chooses.
        let mut defaulted = c.settings.clone();
        defaulted[0].default = Some(json!("cloud"));
        assert!(shown(when, &defaulted, &Map::new()));
        assert!(!shown(when, &defaulted, &saved("local")));
    }

    #[test]
    fn a_start_or_an_action_alone_needs_a_program() {
        for contributes in [
            json!({"start": "boot"}),
            json!({"actions": [{"id": "go", "label": "Go"}]}),
        ] {
            let raw = json!({"contributes": contributes});
            let err = read_section(&raw, folder(&[]).path(), "p", PluginRuntime::Process)
                .unwrap_err()
                .to_string();
            assert!(err.contains("names no entry"), "{raw}: {err}");
        }
    }

    #[test]
    fn wasm_and_js_plugins_take_hooks_and_content_plugins_do_not() {
        let dir = folder(&["tool.wasm", "main.js"]);
        let read = |entry: Option<&str>, runtime| {
            let mut raw = json!({"contributes": {"hooks": ["turn_end"]}});
            if let Some(entry) = entry {
                raw["entry"] = json!(entry);
            }
            read_section(&raw, dir.path(), "p", runtime)
        };
        for (entry, runtime) in [
            ("tool.wasm", PluginRuntime::Wasm),
            ("main.js", PluginRuntime::Js),
        ] {
            let section = read(Some(entry), runtime).unwrap();
            assert_eq!(section.contributes.hooks, ["turn_end"]);
            assert_eq!(section.implied, vec![PluginPower::ReadChats]);
            let err = read(None, runtime).unwrap_err().to_string();
            assert!(err.contains("names no entry"), "{runtime:?}: {err}");
        }
        let err = read(None, PluginRuntime::Content).unwrap_err().to_string();
        assert!(err.contains("content plugin"), "{err}");
    }

    #[test]
    fn hosts_are_plain_addresses_and_bring_the_network() {
        let dir = folder(&["tool.wasm"]);
        let read = |hosts: Value, runtime| {
            let entry = (runtime == PluginRuntime::Wasm).then_some("tool.wasm");
            read_section(
                &json!({"entry": entry, "hosts": hosts}),
                dir.path(),
                "p",
                runtime,
            )
        };
        let fine = json!([
            "https://api.example.com/v1",
            "http://localhost:8888",
            "http://127.0.0.1:80",
            "http://[::1]:8080",
            "https://1.1.1.1"
        ]);
        let section = read(fine.clone(), PluginRuntime::Wasm).unwrap();
        assert_eq!(json!(section.hosts), fine);
        assert_eq!(section.implied, vec![PluginPower::Network]);
        let none = read(json!([]), PluginRuntime::Js).unwrap();
        assert_eq!(none.hosts, Some(Vec::new()));
        assert!(none.implied.is_empty());

        for (hosts, says) in [
            (json!("https://a.example"), "a list of addresses"),
            (json!(null), "a list of addresses"),
            (json!([1]), "a list of addresses"),
            (json!(["https://*.example.com"]), "no wildcard"),
            (json!(["https://me:pw@a.example"]), "plain http"),
            (json!(["https://a.example/?q=1"]), "plain http"),
            (json!(["ftp://a.example"]), "plain http"),
            (json!(["a.example"]), "plain http"),
            (json!(["http://localhost"]), "name its port"),
            (json!(["http://app.localhost:80"]), "written localhost"),
            (json!(["http://127.1:80"]), "in full"),
            (json!(["https://A.example"]), "in full"),
            (json!(["http://192.168.1.4:8888"]), "private network"),
            (json!(["http://169.254.169.254"]), "private network"),
            (json!(["https://a.example/v1/../admin"]), ".."),
            (json!(["https://a.example/%2E%2E/admin"]), ".."),
            (
                json!(["https://a.example", "https://a.example"]),
                "two hosts",
            ),
            (
                json!(
                    (0..17)
                        .map(|i| format!("https://a{i}.example"))
                        .collect::<Vec<_>>()
                ),
                "at most 16",
            ),
        ] {
            let err = read(hosts.clone(), PluginRuntime::Wasm)
                .unwrap_err()
                .to_string();
            assert!(err.contains(says), "{hosts}: {err}");
        }
        for runtime in [PluginRuntime::Process, PluginRuntime::Content] {
            let err = read(json!([]), runtime).unwrap_err().to_string();
            assert!(err.contains("no other plugin"), "{runtime:?}: {err}");
        }
    }

    #[test]
    fn mistakes_in_hooks_setup_and_terminal_chats_are_named() {
        let dir = folder(&["bin/plugin", "main.js"]);
        let refused = |top: Value, runtime: PluginRuntime, says: &str| {
            let mut raw = top;
            raw["entry"] = json!(if runtime == PluginRuntime::Js {
                "main.js"
            } else {
                "bin/plugin"
            });
            let err = read_section(&raw, dir.path(), "p", runtime)
                .unwrap_err()
                .to_string();
            assert!(err.contains(says), "{raw}: {err}");
        };
        let contributes = |c: Value, says: &str| {
            refused(json!({"contributes": c}), PluginRuntime::Process, says);
        };
        let choice = json!({"key": "server", "type": "enum", "label": "S", "options": ["a", "b"]});
        let text = json!({"key": "url", "type": "string", "label": "U"});
        let when = |key: &str, values: Value| {
            json!({"settings": [choice, text,
                {"key": "k", "type": "string", "label": "K", "show_when": {"key": key, "in": values}}]})
        };

        contributes(json!({"hooks": ["turn_steer"]}), "name one of them too");
        contributes(
            json!({"hooks": ["turn_command", "chat_deleted"]}),
            "name one of them too",
        );
        contributes(json!({"hooks": ["chat_gone"]}), "chat_rewound");
        contributes(json!({"start": "login"}), "one word");
        contributes(json!({"start": true}), "one word");
        contributes(
            json!({"actions": [{"id": "a-b", "label": "A"}]}),
            "underscores",
        );
        contributes(json!({"actions": [{"id": "a", "label": " "}]}), "label");
        contributes(
            json!({"actions": [{"id": "a", "label": "A"}, {"id": "a", "label": "B"}]}),
            "two actions",
        );
        contributes(
            json!({"actions": [{"id": "a", "label": "A", "confirm": "x".repeat(301)}]}),
            "300 characters",
        );
        contributes(
            json!({"actions": (0..9).map(|i| json!({"id": format!("a{i}"), "label": "A"})).collect::<Vec<_>>()}),
            "at most 8",
        );
        contributes(
            json!({"actions": [{"id": "a", "label": "A", "show_when": {"key": "server", "in": ["a"]}}]}),
            "enum or boolean",
        );
        contributes(when("url", json!(["x"])), "enum or boolean");
        contributes(when("server", json!([])), "lists no value");
        contributes(when("server", json!(["c"])), "not one of its options");
        contributes(
            json!({"settings": [choice,
                {"key": "on", "type": "boolean", "label": "On", "show_when": {"key": "server", "in": ["a"]}},
                {"key": "k", "type": "string", "label": "K", "show_when": {"key": "on", "in": [true]}}]}),
            "of its own",
        );
        contributes(
            json!({"settings": [
                {"key": "on", "type": "boolean", "label": "On", "show_when": {"key": "on", "in": [true]}}]}),
            "of its own",
        );
        for c in [
            json!({"start": "boot"}),
            json!({"actions": [{"id": "a", "label": "A"}]}),
        ] {
            refused(
                json!({"contributes": c}),
                PluginRuntime::Js,
                "only a process plugin",
            );
        }
        refused(
            json!({"terminal_chats": "yes"}),
            PluginRuntime::Process,
            "true or false",
        );
        refused(
            json!({"terminal_chats": true}),
            PluginRuntime::Process,
            "has neither",
        );
    }

    #[test]
    fn hyphenated_icons_and_setting_placeholders_round_trip() {
        let dir = folder(&["main.js", "view.html"]);
        let raw = json!({
            "entry": "main.js",
            "contributes": {
                "composer_inputs": [{"id": "wand", "label": "Wand", "icon": "magic-wand"}],
                "views": [{"id": "main", "title": "Main", "place": "sidebar", "icon": "note-pencil", "entry": "view.html"}],
                "settings": [
                    {"key": "base_url", "type": "string", "label": "Address", "placeholder": "http://127.0.0.1:8080/v1"}
                ]
            }
        });
        let section = read_section(&raw, dir.path(), "p", PluginRuntime::Js).unwrap();
        assert_eq!(
            section.contributes.composer_inputs[0].icon.as_deref(),
            Some("magic-wand")
        );
        assert_eq!(
            section.contributes.views[0].icon.as_deref(),
            Some("note-pencil")
        );
        assert_eq!(
            section.contributes.settings[0].placeholder.as_deref(),
            Some("http://127.0.0.1:8080/v1")
        );

        let bad = json!({
            "entry": "main.js",
            "contributes": {
                "composer_inputs": [{"id": "wand", "label": "Wand", "icon": "magic-"}]
            }
        });
        assert!(read_section(&bad, dir.path(), "p", PluginRuntime::Js).is_err());
    }
}

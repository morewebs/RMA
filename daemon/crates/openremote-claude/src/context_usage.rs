//! Claude Code's answer to `get_context_usage`: the numbers its own
//! `/context` shows, read into the shared shape. Fields an older or newer
//! CLI leaves out are left out here too.

use std::collections::BTreeMap;

use openremote_harness::context::{AutoCompact, ContextItem, ContextPart, ContextUsage, PartKind};
use serde_json::Value;

pub fn read(body: &Value) -> Option<ContextUsage> {
    let window = body
        .get("maxTokens")
        .and_then(Value::as_u64)
        .filter(|window| *window > 0)?;
    let parts = body
        .get("categories")?
        .as_array()?
        .iter()
        .filter_map(|category| part(category, body))
        .collect();
    Some(ContextUsage {
        used: tokens(body, "totalTokens"),
        window,
        parts,
        auto_compact: auto_compact(body, window),
    })
}

fn part(category: &Value, body: &Value) -> Option<ContextPart> {
    let name = category.get("name")?.as_str()?.to_string();
    let deferred = category.get("isDeferred").and_then(Value::as_bool) == Some(true);
    // CLIs before the ids named the same parts in words.
    let id = match category.get("id").and_then(Value::as_str) {
        Some(id) => id.to_string(),
        None => name
            .to_lowercase()
            .replace(['(', ')'], "")
            .replace([' ', '-'], "_"),
    };
    let kind = match category.get("kind").and_then(Value::as_str) {
        Some("free") => PartKind::Free,
        Some("buffer") => PartKind::Buffer,
        Some("deferred") => PartKind::Deferred,
        Some(_) => PartKind::Used,
        None if deferred => PartKind::Deferred,
        None if id == "free_space" => PartKind::Free,
        None if id.ends_with("_buffer") => PartKind::Buffer,
        None => PartKind::Used,
    };
    Some(ContextPart {
        items: items(&id, body),
        tokens: tokens(category, "tokens"),
        id,
        name,
        kind,
    })
}

fn items(id: &str, body: &Value) -> Vec<ContextItem> {
    let mut items = match id {
        "messages" => messages(body),
        "mcp_tools" => servers(body, true),
        "mcp_tools_deferred" => servers(body, false),
        "mcp_instructions" | "mcp_server_instructions" => {
            named(body.get("mcpInstructions"), &["serverName", "name"])
        }
        "skills" => named(body.pointer("/skills/skillFrontmatter"), &["name"]),
        "memory_files" => named(body.get("memoryFiles"), &["path"])
            .into_iter()
            .map(|item| ContextItem {
                name: short_path(&item.name),
                ..item
            })
            .collect(),
        "agents" | "custom_agents" => named(body.get("agents"), &["agentType", "name"]),
        _ => Vec::new(),
    };
    items.retain(|item| item.tokens > 0);
    items.sort_by(|a, b| b.tokens.cmp(&a.tokens).then_with(|| a.name.cmp(&b.name)));
    items
}

fn messages(body: &Value) -> Vec<ContextItem> {
    let Some(split) = body.get("messageBreakdown") else {
        return Vec::new();
    };
    [
        ("Tool results", "toolResultTokens"),
        ("Tool calls", "toolCallTokens"),
        ("Replies", "assistantMessageTokens"),
        ("Your messages", "userMessageTokens"),
        ("Attachments", "attachmentTokens"),
        ("Redirected context", "redirectedContextTokens"),
        ("Other", "unattributedTokens"),
    ]
    .into_iter()
    .map(|(name, key)| ContextItem {
        name: name.to_string(),
        tokens: tokens(split, key),
        count: None,
    })
    .collect()
}

/// MCP tools added up by the server they come from: a chat can have
/// hundreds, and the server is what someone can turn off.
fn servers(body: &Value, loaded: bool) -> Vec<ContextItem> {
    let mut sums: BTreeMap<&str, (u64, usize)> = BTreeMap::new();
    for tool in list(body.get("mcpTools")) {
        // A CLI that does not say has loaded them all.
        if tool
            .get("isLoaded")
            .and_then(Value::as_bool)
            .unwrap_or(true)
            != loaded
        {
            continue;
        }
        let server = tool
            .get("serverName")
            .and_then(Value::as_str)
            .unwrap_or("Other");
        let sum = sums.entry(server).or_default();
        sum.0 += tokens(tool, "tokens");
        sum.1 += 1;
    }
    sums.into_iter()
        .map(|(server, (tokens, count))| ContextItem {
            name: server.to_string(),
            tokens,
            count: Some(count),
        })
        .collect()
}

fn named(rows: Option<&Value>, keys: &[&str]) -> Vec<ContextItem> {
    list(rows)
        .iter()
        .filter_map(|row| {
            let name = keys
                .iter()
                .find_map(|key| row.get(*key).and_then(Value::as_str))?;
            Some(ContextItem {
                name: name.to_string(),
                tokens: tokens(row, "tokens"),
                count: None,
            })
        })
        .collect()
}

fn auto_compact(body: &Value, window: u64) -> Option<AutoCompact> {
    let enabled = body.get("isAutoCompactEnabled")?.as_bool()?;
    let source = body.get("autocompactSource").and_then(Value::as_str);
    Some(AutoCompact {
        enabled,
        // Every other source is a size the CLI picked itself.
        chosen: (source == Some("settings")).then_some(window),
        // The CLI lets the environment win over what `/autocompact` writes.
        can_change: enabled && source.is_some_and(|source| source != "env"),
    })
}

/// The file and its folder: enough to tell two CLAUDE.md files apart.
fn short_path(path: &str) -> String {
    let parts: Vec<&str> = path.split(['/', '\\']).filter(|p| !p.is_empty()).collect();
    parts[parts.len().saturating_sub(2)..].join("/")
}

fn tokens(value: &Value, key: &str) -> u64 {
    value.get(key).and_then(Value::as_u64).unwrap_or(0)
}

fn list(value: Option<&Value>) -> &[Value] {
    value
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The shape Claude Code 2.1.357 answers with, cut down.
    fn answer() -> Value {
        json!({
            "totalTokens": 30_000, "maxTokens": 400_000, "autocompactSource": "settings",
            "isAutoCompactEnabled": true,
            "categories": [
                {"id": "system_prompt", "name": "System prompt", "tokens": 2_500, "kind": "used"},
                {"id": "mcp_tools", "name": "MCP tools", "tokens": 700, "kind": "used"},
                {"id": "mcp_tools_deferred", "name": "MCP tools (deferred)", "tokens": 50,
                 "kind": "deferred", "isDeferred": true},
                {"id": "memory_files", "name": "Memory files", "tokens": 90, "kind": "used"},
                {"id": "messages", "name": "Messages", "tokens": 26_000, "kind": "used"},
                {"id": "autocompact_buffer", "name": "Autocompact buffer", "tokens": 33_000, "kind": "buffer"},
                {"id": "free_space", "name": "Free space", "tokens": 337_000, "kind": "free"}
            ],
            "mcpTools": [
                {"name": "mcp__a__x", "serverName": "a", "tokens": 100, "isLoaded": true},
                {"name": "mcp__b__y", "serverName": "b", "tokens": 400, "isLoaded": true},
                {"name": "mcp__a__z", "serverName": "a", "tokens": 200, "isLoaded": true},
                {"name": "mcp__c__w", "serverName": "c", "tokens": 50, "isLoaded": false}
            ],
            "memoryFiles": [{"path": "C:\\Users\\someone\\project\\CLAUDE.md", "type": "Project", "tokens": 90}],
            "messageBreakdown": {"toolResultTokens": 20_000, "userMessageTokens": 6_000, "toolCallTokens": 0}
        })
    }

    fn items_of(usage: &ContextUsage, id: &str) -> Vec<(String, u64, Option<usize>)> {
        let part = usage.parts.iter().find(|p| p.id == id).expect("the part");
        part.items
            .iter()
            .map(|i| (i.name.clone(), i.tokens, i.count))
            .collect()
    }

    #[test]
    fn each_part_keeps_its_size_and_says_what_it_is_made_of() {
        let usage = read(&answer()).expect("a reading");
        assert_eq!((usage.used, usage.window), (30_000, 400_000));
        assert_eq!(
            items_of(&usage, "mcp_tools"),
            [("b".into(), 400, Some(1)), ("a".into(), 300, Some(2))]
        );
        assert_eq!(
            items_of(&usage, "mcp_tools_deferred"),
            [("c".into(), 50, Some(1))]
        );
        assert_eq!(
            items_of(&usage, "messages"),
            [
                ("Tool results".into(), 20_000, None),
                ("Your messages".into(), 6_000, None)
            ]
        );
        assert_eq!(
            items_of(&usage, "memory_files"),
            [("project/CLAUDE.md".into(), 90, None)]
        );
    }

    #[test]
    fn a_cli_without_ids_or_kinds_is_read_by_name() {
        let mut body = answer();
        for category in body["categories"].as_array_mut().unwrap() {
            let category = category.as_object_mut().unwrap();
            category.remove("id");
            category.remove("kind");
        }
        let kinds: Vec<_> = read(&body)
            .expect("a reading")
            .parts
            .into_iter()
            .map(|p| (p.id, p.kind))
            .collect();
        assert_eq!(kinds[2], ("mcp_tools_deferred".into(), PartKind::Deferred));
        assert_eq!(kinds[5], ("autocompact_buffer".into(), PartKind::Buffer));
        assert_eq!(kinds[6], ("free_space".into(), PartKind::Free));
    }

    #[test]
    fn the_auto_compact_size_is_only_offered_where_the_setting_decides() {
        let with = |source: &str| {
            let mut body = answer();
            body["autocompactSource"] = json!(source);
            read(&body).and_then(|u| u.auto_compact).expect("a reading")
        };
        assert_eq!(with("settings").chosen, Some(400_000));
        assert!(with("settings").can_change);
        assert_eq!(with("model-default").chosen, None);
        assert!(with("model-default").can_change);
        assert!(!with("env").can_change);
    }

    #[test]
    fn an_answer_with_no_window_is_no_reading() {
        assert_eq!(read(&json!({})), None);
        assert_eq!(read(&json!({"maxTokens": 0, "categories": []})), None);
    }
}

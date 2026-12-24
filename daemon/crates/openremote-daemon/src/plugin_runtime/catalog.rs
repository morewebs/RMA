//! Bound what plugin schemas add to the MCP list without replacing tool
//! identities. The App still approves each original tool, not a gateway
//! that can run every plugin.

use std::hash::{DefaultHasher, Hash, Hasher};

use serde_json::{Value, json};

use super::{error_result, tool_result};

pub(crate) const INFO_TOOL: &str = "plugin_tool_info";
const RICH_BYTES: usize = 8 * 1024;
const DESCRIPTION_BYTES: usize = 48;
const DETAIL_BYTES: usize = 6 * 1024;
/// Compact plugin tool stubs listed in `tools/list` with a word on their
/// arguments, so a large set of installed plugins does not inflate every turn.
/// Most Apps are listed no more than these: some models take at most 128 tools
/// in a request.
const MAX_COMPACT_TOOLS: usize = 64;

/// How many plugin tools a chat's App is listed. One that loads a definition
/// only when it is needed (`PluginRuntime::loads_tools_on_demand`) sends none
/// of them with a request, so it gets every tool under its own name.
fn room(on_demand: bool) -> usize {
    if on_demand {
        usize::MAX
    } else {
        MAX_COMPACT_TOOLS
    }
}

fn utf8_prefix(text: &str, bytes: usize) -> &str {
    let mut end = bytes.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

fn info_definition(left_out: usize) -> Value {
    let mut definition = json!({
        "name": INFO_TOOL,
        "description": "Read one installed plugin tool's argument schema. Does not run it. Call the named tool directly after inspection.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "name": {"type": "string", "description": "Full plugin tool name from the tool list."},
                "cursor": {"type": "string", "description": "Continue metadata using a returned cursor."}
            },
            "required": ["name"]
        },
        "annotations": {"readOnlyHint": true}
    });
    if left_out > 0 {
        definition["description"] = json!(format!(
            "Read one installed plugin tool's argument schema. Does not run it. Call the named tool directly after inspection. {left_out} more plugin tools are not on this list: call this without a name to see them."
        ));
        definition["inputSchema"]["required"] = json!([]);
    }
    definition
}

/// Whether these fit a request with their full definitions.
fn is_rich(tools: &[Value]) -> bool {
    let mut bytes = 2_usize; // Brackets around the tool array.
    tools.iter().all(|tool| {
        bytes = bytes.saturating_add(tool.to_string().len() + 1);
        bytes <= RICH_BYTES
    })
}

/// The tools of `tools` a compact listing for this App has no place for.
pub(super) fn left_out(tools: &[Value], on_demand: bool) -> &[Value] {
    let room = room(on_demand);
    if tools.len() <= room || is_rich(tools) {
        return &[];
    }
    &tools[room..]
}

/// What to do about a tool the App was not listed. It is not run another way
/// (through a shell, say): the App would then approve that way and not the
/// tool, past the rules the user set for the tool's own name.
pub(super) const NOT_LISTED: &str = "Your tool list has no place for this one, so you cannot call it. If the task needs it, tell the user: turning off plugins this chat does not need brings it onto the list of a new chat.";

/// The tools left off the list, by name, and what to do about one.
pub(super) fn names(tools: &[Value]) -> Value {
    let mut out = String::from(
        "Plugin tools not on your list (plugin_tool_info has the arguments of each):\n",
    );
    for (at, tool) in tools.iter().enumerate() {
        let name = tool["name"].as_str().unwrap_or("");
        let about = tool["description"].as_str().unwrap_or("").trim();
        let line = format!(
            "- {name}: {}\n",
            utf8_prefix(about, DESCRIPTION_BYTES).trim_end()
        );
        if out.len() + line.len() > DETAIL_BYTES {
            out.push_str(&format!("and {} more.\n", tools.len() - at));
            break;
        }
        out.push_str(&line);
    }
    out.push_str(NOT_LISTED);
    tool_result(json!(out))
}

pub(crate) fn listing(tools: Vec<Value>, on_demand: bool) -> Vec<Value> {
    if is_rich(&tools) {
        return tools;
    }
    let total = tools.len();
    let shown = total.min(room(on_demand));
    if total > shown {
        eprintln!(
            "plugins: listing first {shown} of {total} plugin tools in compact mode to protect prompt budget"
        );
    }
    let mut compact = Vec::with_capacity(shown + 1);
    for (at, tool) in tools.into_iter().take(shown).enumerate() {
        let description = tool["description"].as_str().unwrap_or("").trim();
        let short = utf8_prefix(description, DESCRIPTION_BYTES).trim_end();
        let dots = if short.len() < description.len() {
            "..."
        } else {
            ""
        };
        // Past the first ones each costs as little as it can.
        let args = if at < MAX_COMPACT_TOOLS {
            " Use plugin_tool_info for args."
        } else {
            ""
        };
        let summary = format!("{short}{dots}{args}");
        compact.push(json!({
            "name": tool["name"],
            "description": summary.trim(),
            "inputSchema": {"type": "object", "additionalProperties": true},
            "annotations": {"readOnlyHint": tool["annotations"]["readOnlyHint"]},
        }));
    }
    compact.push(info_definition(total - shown));
    compact
}

/// An exact tool definition, with a continuation for legacy large schemas.
/// The cursor is tied to the definition, not state kept between calls.
pub(super) fn details(definition: &Value, cursor: Option<&str>) -> Value {
    let raw = definition.to_string();
    let mut hash = DefaultHasher::new();
    raw.hash(&mut hash);
    let revision = format!("{:016x}", hash.finish());
    let offset = match cursor {
        None => Some(0),
        Some(cursor) => cursor
            .split_once(':')
            .filter(|(key, _)| *key == revision)
            .and_then(|(_, pos)| pos.parse().ok()),
    };
    let Some((offset, rest)) = offset.and_then(|pos| raw.get(pos..).map(|rest| (pos, rest))) else {
        return error_result(
            "The plugin tool cursor is stale or invalid. Look up the tool without a cursor.",
        );
    };
    let page = utf8_prefix(rest, DETAIL_BYTES);
    if page.len() == rest.len() {
        return tool_result(json!(page));
    }
    let next = offset + page.len();
    json!({"content": [
        {"type": "text", "text": page},
        {"type": "text", "text": format!("Definition continues. Next cursor: {revision}:{next}")}
    ]})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_pages_are_bounded_lossless_and_tied_to_the_definition() {
        let tool = json!({"name": "notes__find", "description": "ab🍀".repeat(2_500)});
        let raw = tool.to_string();
        let mut cursor = None;
        let mut read = String::new();
        loop {
            let reply = details(&tool, cursor.as_deref());
            let chunk = reply["content"][0]["text"].as_str().unwrap();
            assert!(chunk.len() <= DETAIL_BYTES);
            read.push_str(chunk);
            let Some(next) = reply["content"][1]["text"].as_str() else {
                break;
            };
            let next = next.rsplit_once(' ').unwrap().1;
            assert_eq!(
                details(&json!({"name":"other__tool"}), Some(next))["isError"],
                true
            );
            cursor = Some(next.to_string());
        }
        assert_eq!(read, raw);
        assert_eq!(details(&tool, Some("invalid"))["isError"], true);
    }

    #[test]
    fn escaping_is_counted_and_small_catalogs_remain_unchanged() {
        let one = json!({
            "name": "notes__find", "description": "Notes",
            "inputSchema": {"type": "object", "description": "\\".repeat(3_100)},
            "annotations": {"readOnlyHint": true}
        });
        assert_eq!(listing(vec![one.clone()], false), vec![one.clone()]);
        let many = listing(vec![one.clone(), one], false);
        assert_eq!(many[2]["name"], INFO_TOOL);
        assert!(many[0]["inputSchema"].get("description").is_none());
        assert_eq!(many[0]["annotations"]["readOnlyHint"], true);
    }

    #[test]
    fn compact_listing_caps_total_stubs_for_plugin_heavy_installs() {
        let tools: Vec<Value> = (0..90)
            .map(|i| {
                json!({
                    "name": format!("p{}__t{i}", i / 10),
                    "description": "A plugin tool with a long enough description to trigger compact mode.",
                    "inputSchema": {"type": "object", "properties": {"q": {"type": "string", "description": "x".repeat(120)}}},
                    "annotations": {"readOnlyHint": true}
                })
            })
            .collect();
        let missing = left_out(&tools, false);
        assert_eq!(missing.len(), 26);
        let named = names(missing).to_string();
        assert!(named.contains("p6__t64") && named.contains("p8__t89"));
        // A way around the App's own approval of the tool is never offered.
        assert!(!named.contains("rma-cli") && !named.contains("plugins/call"));
        assert!(named.contains("turning off plugins"), "{named}");
        assert!(left_out(&tools[..64], false).is_empty());
        let listed = listing(tools.clone(), false);
        assert_eq!(listed.len(), MAX_COMPACT_TOOLS + 1);
        let info = listed.last().unwrap();
        assert_eq!(info["name"], INFO_TOOL);
        // The agent is told what its list leaves out, and only then.
        let about = info["description"].as_str().unwrap();
        assert!(about.contains("26 more plugin tools"), "{about}");
        let all_listed = listing(tools[..64].to_vec(), false);
        let info = all_listed.last().unwrap();
        assert!(
            !info["description"]
                .as_str()
                .unwrap()
                .contains("more plugin")
        );
        assert_eq!(info["inputSchema"]["required"], json!(["name"]));
    }

    #[test]
    fn an_app_that_loads_tools_on_demand_is_listed_every_one_under_its_own_name() {
        let tools: Vec<Value> = (0..90)
            .map(|i| {
                json!({
                    "name": format!("p{}__t{i}", i / 10),
                    "description": "A plugin tool with a long enough description to trigger compact mode.",
                    "inputSchema": {"type": "object", "description": "x".repeat(120)},
                    "annotations": {"readOnlyHint": false}
                })
            })
            .collect();
        assert!(left_out(&tools, true).is_empty());
        let listed = listing(tools.clone(), true);
        assert_eq!(listed.len(), 91);
        for (tool, stub) in tools.iter().zip(&listed) {
            assert_eq!(tool["name"], stub["name"]);
            assert_eq!(stub["annotations"]["readOnlyHint"], false);
        }
        assert!(listed[89].to_string().len() < listed[0].to_string().len());
        let info = listed.last().unwrap();
        assert_eq!(info["name"], INFO_TOOL);
        assert_eq!(info["inputSchema"]["required"], json!(["name"]));
    }
}

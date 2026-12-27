//! `openremote-daemon chat-hook`: what an App runs before and after each of
//! a chat's tool calls, so plugins can stop a call or change what the agent
//! reads of its result. The App hands its own hook JSON on stdin; this turns
//! it into the one shape plugins know, asks the daemon, and answers in the
//! App's shape again.
//!
//! Every failure answers nothing, which each App reads as "go on". It never
//! says a call is allowed: that would skip the App's own permission question.

use std::io::Read;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use serde_json::{Map, Value, json};

/// Longer than the daemon gives the plugins, shorter than the App gives us.
const ASK_TIME: Duration = Duration::from_secs(8);

/// A longer output stays as the App made it. Escaped as JSON it must still fit
/// the daemon's limit for one call.
const PERSISTED_LIMIT: u64 = 8 * 1024 * 1024;

/// One tool call as plugins see it.
#[derive(Debug, PartialEq)]
pub struct Call {
    pub phase: Phase,
    pub id: String,
    pub name: String,
    pub kind: &'static str,
    pub input: Value,
    /// What the agent would read. None before the call, and where the App
    /// does not say.
    pub output: Option<String>,
    pub is_error: bool,
    /// Whether the App takes a replacement for this result.
    pub can_replace: bool,
    /// The subagent that made the call, by the App's own id and its type.
    pub agent: Option<Value>,
    /// The App's own word for how it asks before a call.
    pub mode: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Start,
    End,
}

fn text<'a>(v: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter().find_map(|k| v.get(k).and_then(Value::as_str))
}

/// What sort of tool a name is, across the Apps' own names.
pub fn kind_of(name: &str) -> &'static str {
    if name.starts_with("mcp__") {
        return "mcp";
    }
    match name.to_ascii_lowercase().as_str() {
        "bash"
        | "powershell"
        | "shell"
        | "run_terminal_command"
        | "run_terminal_cmd"
        | "exec_command" => "shell",
        "read" | "read_file" => "read",
        "grep" | "glob" | "grep_search" | "find" | "ls" | "list" | "list_dir" => "search",
        "webfetch" | "web_fetch" | "fetch" => "fetch",
        "edit" | "write" | "edit_file" | "write_file" | "multiedit" | "notebookedit"
        | "apply_patch" | "patch" | "search_replace" => "edit",
        "use_tool" => "mcp",
        _ => "other",
    }
}

/// The input under the keys every App shares for its kind. Whatever else the
/// App sent stays beside them.
pub fn shared_input(kind: &str, input: &Value) -> Value {
    let mut out: Map<String, Value> = input.as_object().cloned().unwrap_or_default();
    let keys: &[(&str, &[&str])] = match kind {
        "shell" => &[("command", &["command", "cmd"])],
        "read" | "edit" => &[(
            "path",
            &[
                "path",
                "file_path",
                "filePath",
                "target_file",
                "notebook_path",
            ],
        )],
        "search" => &[("pattern", &["pattern", "query"]), ("path", &["path"])],
        "fetch" => &[("url", &["url"])],
        _ => &[],
    };
    for (shared, names) in keys {
        if let Some(found) = names.iter().find_map(|n| input.get(n)).cloned() {
            out.insert((*shared).to_string(), found);
        }
    }
    Value::Object(out)
}

/// The whole of an output Claude Code found too long to hand over: it gives
/// the head of it and keeps the rest in a file.
fn persisted(response: &Value) -> Option<String> {
    let path = std::path::Path::new(text(response, &["persistedOutputPath"])?);
    let size = std::fs::metadata(path).ok()?.len();
    (size <= PERSISTED_LIMIT)
        .then(|| std::fs::read(path).ok())
        .flatten()
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

/// Where the text the agent reads sits in Claude Code's own result objects.
fn claude_text(response: &Value) -> (Option<String>, bool) {
    if let Some(s) = response.as_str() {
        return (Some(s.to_string()), true);
    }
    if let Some(blocks) = response.as_array() {
        let words: Vec<&str> = blocks.iter().filter_map(|b| text(b, &["text"])).collect();
        // A picture in the result would be lost by a replacement.
        return (Some(words.join("\n")), words.len() == blocks.len());
    }
    if response.get("stdout").is_some() || response.get("stderr").is_some() {
        // A picture a command printed, as one long line of data.
        if response.get("isImage") == Some(&json!(true)) {
            return (None, false);
        }
        if let Some(whole) = persisted(response) {
            return (Some(whole), true);
        }
        // Other words in the place of the head would lose the way to the rest.
        let whole = response.get("persistedOutputPath").is_none();
        let side = |k| text(response, &[k]).unwrap_or_default();
        let (out, err) = (side("stdout"), side("stderr"));
        let joined = [out, err]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        return (Some(joined), whole);
    }
    if response.get("type") == Some(&json!("text")) {
        if let Some(s) = response.pointer("/file/content").and_then(Value::as_str) {
            return (Some(s.to_string()), true);
        }
    }
    if let Some(s) = text(response, &["result"]) {
        return (Some(s.to_string()), true);
    }
    if response.get("mode").is_some() {
        if let Some(s) = text(response, &["content"]) {
            return (Some(s.to_string()), true);
        }
    }
    // Glob, and Grep unless it is asked for more, give a list and no text.
    if let Some(names) = response.get("filenames").and_then(Value::as_array) {
        let names: Vec<&str> = names.iter().filter_map(Value::as_str).collect();
        return (Some(names.join("\n")), false);
    }
    (Some(response.to_string()), false)
}

/// The result with its text swapped, in the shape Claude Code checks it
/// against: a result of another shape is ignored.
fn claude_replaced(response: &Value, output: &str) -> Value {
    let mut new = response.clone();
    if response.is_array() {
        return json!([{"type": "text", "text": output}]);
    }
    if response.get("stdout").is_some() || response.get("stderr").is_some() {
        new["stdout"] = json!(output);
        new["stderr"] = json!("");
        // The replacement stands for the whole output, not its saved copy.
        if let Some(fields) = new.as_object_mut() {
            fields.remove("persistedOutputPath");
            fields.remove("persistedOutputSize");
        }
    } else if let Some(content) = response.pointer("/file/content").and_then(Value::as_str) {
        let first = response
            .pointer("/file/startLine")
            .and_then(Value::as_u64)
            .unwrap_or(1);
        let (lines, start) = numbered(content, output, first);
        new["file"]["numLines"] = json!(lines.lines().count());
        new["file"]["content"] = json!(lines);
        new["file"]["startLine"] = json!(start);
    } else if response.get("result").is_some() {
        new["result"] = json!(output);
    } else if response.get("content").is_some() {
        new["content"] = json!(output);
    } else {
        return json!(output);
    }
    new
}

/// Claude Code numbers a read's lines from `startLine`. Replaced words that
/// open with a run of the file's own lines keep those lines' real numbers;
/// other words are numbered past the file, so no number names a line it does
/// not show.
fn numbered(content: &str, output: &str, first: u64) -> (String, u64) {
    let file: Vec<&str> = content.lines().collect();
    let out: Vec<&str> = output.lines().collect();
    let run = |at: usize| {
        file[at..]
            .iter()
            .zip(&out)
            .take_while(|(a, b)| a == b)
            .count()
    };
    let best = (0..file.len())
        .map(|at| (run(at), at))
        .max_by_key(|&(length, at)| (length, std::cmp::Reverse(at)));
    match best {
        Some((length, at)) if length == out.len() && length > 0 => {
            (output.to_string(), first + at as u64)
        }
        _ => (output.to_string(), first + file.len() as u64),
    }
}

/// The text of a result in the Apps that send it plain or as MCP blocks, and
/// whether that is all there is to it: words put in the place of a picture
/// would lose it.
fn plain_text(response: &Value) -> (String, bool) {
    if let Some(s) = response.as_str() {
        return (s.to_string(), true);
    }
    if let Some(s) = text(
        response,
        &["output_for_prompt", "output", "content", "text"],
    ) {
        return (s.to_string(), true);
    }
    let blocks = response
        .as_array()
        .or_else(|| response.get("content").and_then(Value::as_array));
    if let Some(blocks) = blocks {
        let words: Vec<&str> = blocks.iter().filter_map(|b| text(b, &["text"])).collect();
        return (words.join("\n"), words.len() == blocks.len());
    }
    (response.to_string(), false)
}

/// The text the agent reads in Grok's own results for a read, a list, an MCP
/// call, an edit and a search.
fn grok_text(response: &Value) -> Option<String> {
    let words = [
        "/FileContent/content",
        "/Content/content",
        "/output/OkayOutput",
        "/EditsApplied/tool_output_for_prompt",
    ]
    .iter()
    .find_map(|at| response.pointer(at)?.as_str());
    if let Some(words) = words {
        return Some(words.to_string());
    }
    // A search comes as a list of bytes.
    if response.get("type") != Some(&json!("GrepSearch")) {
        return None;
    }
    let bytes: Option<Vec<u8>> = response["stdout"]
        .as_array()?
        .iter()
        .map(|b| u8::try_from(b.as_u64()?).ok())
        .collect();
    Some(String::from_utf8_lossy(&bytes?).into_owned())
}

/// Whether a file is one an agent looks at instead of reading. Grok gives
/// the text beside the picture and says nothing of the picture.
fn is_picture(input: &Value) -> bool {
    let path = text(input, &["path"]).unwrap_or_default();
    let ending = path.rsplit('.').next().unwrap_or_default();
    ["png", "jpg", "jpeg", "gif", "webp", "bmp", "pdf"]
        .iter()
        .any(|e| ending.eq_ignore_ascii_case(e))
}

/// Read an App's hook input. None for an event or an App this does not know.
pub fn read(app: &str, raw: &Value) -> Option<Call> {
    if !matches!(
        app,
        "claude" | "codex" | "grok" | "opencode" | "pi" | "muse"
    ) {
        return None;
    }
    let event = text(raw, &["hook_event_name"])?;
    let (phase, failed) = match event {
        "PreToolUse" => (Phase::Start, false),
        "PostToolUse" => (Phase::End, false),
        "PostToolUseFailure" => (Phase::End, true),
        _ => return None,
    };
    let mut name = text(raw, &["tool_name", "toolName"])?.to_string();
    let native = raw
        .get("tool_input")
        .or_else(|| raw.get("toolInput"))
        .cloned()
        .unwrap_or(Value::Null);
    let mut input = native.clone();
    // Grok calls every MCP tool through one of its own, and tells of the
    // call with that one's input.
    if app == "grok" {
        if let Some(inner) = text(&native, &["tool_name"]) {
            name = format!("mcp__{inner}");
            input = native.get("tool_input").cloned().unwrap_or(Value::Null);
        }
    }
    // OpenCode's names do not say it: RMA's own script there does.
    let kind = if raw.get("mcp") == Some(&json!(true)) {
        "mcp"
    } else {
        kind_of(&name)
    };
    let input = shared_input(kind, &input);
    let response = raw
        .get("tool_response")
        .or_else(|| raw.get("toolResult"))
        .unwrap_or(&Value::Null);
    let id = text(raw, &["tool_use_id", "toolUseId"]).unwrap_or_default();
    let (output, can_replace) = match phase {
        Phase::Start => (None, false),
        Phase::End if failed => (
            text(raw, &["error"]).map(String::from),
            // Only Grok takes words in place of an error.
            app == "grok",
        ),
        Phase::End if app == "claude" => claude_text(response),
        Phase::End => {
            let (words, whole) = match grok_text(response).filter(|_| app == "grok") {
                Some(words) => (words, true),
                None => plain_text(response),
            };
            let shown = app == "grok" && kind == "read" && is_picture(&input);
            // Codex would make the agent's own script fail at this call.
            let scripted = app == "codex" && id.starts_with("exec-");
            // Muse rejects an answer that carries words for the result.
            let fixed = app == "muse";
            (Some(words), whole && !shown && !scripted && !fixed)
        }
    };
    // Grok names a subagent by its type and its own session.
    let agent = text(raw, &["agent_id"])
        .map(|id| (id, text(raw, &["agent_type"])))
        .or_else(|| {
            let kind = text(raw, &["subagentType"])?;
            Some((text(raw, &["sessionId"]).unwrap_or_default(), Some(kind)))
        });
    Some(Call {
        phase,
        id: id.to_string(),
        kind,
        input,
        name,
        output,
        is_error: failed || raw.get("is_error") == Some(&json!(true)),
        can_replace,
        agent: agent.map(|(id, kind)| json!({"id": id, "type": kind})),
        mode: text(raw, &["permission_mode"]).map(String::from),
    })
}

/// The daemon's answer in the App's own shape; None says nothing, and the
/// call goes on as it was.
pub fn answer(app: &str, raw: &Value, call: &Call, reply: &Value) -> Option<Value> {
    let deny = text(reply, &["deny"]).filter(|s| !s.is_empty());
    let output = text(reply, &["output"]).filter(|_| call.can_replace);
    let context = text(reply, &["context"]).filter(|s| !s.is_empty());
    if call.phase == Phase::Start {
        let why = deny?;
        return Some(match app {
            "opencode" | "pi" => json!({"deny": why}),
            _ => json!({"hookSpecificOutput": {
                "hookEventName": "PreToolUse",
                "permissionDecision": "deny",
                "permissionDecisionReason": why,
            }}),
        });
    }
    if output.is_none() && context.is_none() {
        return None;
    }
    match app {
        // RMA's own scripts there put the note beside the result.
        "opencode" | "pi" => {
            let mut said = json!({});
            for (key, words) in [("output", output), ("context", context)] {
                if let Some(words) = words {
                    said[key] = json!(words);
                }
            }
            Some(said)
        }
        // Codex has no replace field: a block after the call puts its reason
        // where the output was. It ignores a block with a blank reason.
        "codex" if output.is_some() => {
            let output = output.map(|s| {
                if s.trim().is_empty() {
                    "(no output)"
                } else {
                    s
                }
            });
            let words: Vec<&str> = output.into_iter().chain(context).collect();
            Some(json!({"decision": "block", "reason": words.join("\n\n")}))
        }
        _ => {
            let event = text(raw, &["hook_event_name"])?;
            let mut fields = json!({"hookEventName": event});
            if let Some(output) = output {
                fields["updatedToolOutput"] = if app == "claude" {
                    claude_replaced(raw.get("tool_response").unwrap_or(&Value::Null), output)
                } else {
                    json!(output)
                };
            }
            if let Some(note) = context {
                fields["additionalContext"] = json!(note);
            }
            Some(json!({"hookSpecificOutput": fields}))
        }
    }
}

struct Config {
    app: String,
    session: String,
    port: u16,
    data_dir: PathBuf,
}

fn parse(args: &[String]) -> Option<Config> {
    let value = |flag: &str| {
        args.iter()
            .position(|a| a == flag)
            .and_then(|i| args.get(i + 1))
    };
    Some(Config {
        app: value("--app")?.clone(),
        session: value("--session")?.clone(),
        port: value("--port")?.parse().ok()?,
        data_dir: value("--data-dir")?.into(),
    })
}

/// Ask the daemon what the plugins say of this call.
async fn ask(config: &Config, call: &Call) -> Option<Value> {
    let token = std::fs::read_to_string(config.data_dir.join("token")).ok()?;
    // The daemon may have restarted on another port since the chat began.
    let port = std::fs::read_to_string(config.data_dir.join(crate::mcp_chat::PORT_FILE))
        .ok()
        .and_then(|p| p.trim().parse().ok())
        .filter(|&p: &u16| p != 0)
        .unwrap_or(config.port);
    let mut tool = json!({"name": call.name, "kind": call.kind, "input": call.input});
    if let Some(agent) = &call.agent {
        tool["agent"] = agent.clone();
    }
    let body = json!({
        "phase": match call.phase { Phase::Start => "start", Phase::End => "end" },
        "call": call.id,
        "tool": tool,
        "output": call.output,
        "is_error": call.is_error,
        "can_replace": call.can_replace,
        "mode": call.mode,
    });
    let url = format!(
        "http://127.0.0.1:{port}/sessions/{}/plugins/tool-hook",
        config.session
    );
    let bearer = format!("Bearer {}", token.trim());
    let body = serde_json::to_vec(&body).ok()?;
    let response = openremote_cloud::https::Http::new()
        .request_within(
            ASK_TIME,
            "POST",
            &url,
            &[("authorization", bearer.as_str())],
            Some(("application/json", body)),
        )
        .await
        .ok()?;
    if response.status != 200 {
        return None;
    }
    serde_json::from_slice(&response.body).ok()
}

pub async fn run(args: &[String]) -> ExitCode {
    let Some(config) = parse(args) else {
        eprintln!(
            "usage: openremote-daemon chat-hook --app <id> --session <id> --port <port> --data-dir <dir>"
        );
        // Not 2: some Apps read that as "stop the call".
        return ExitCode::SUCCESS;
    };
    let mut raw = String::new();
    if std::io::stdin().read_to_string(&mut raw).is_err() {
        return ExitCode::SUCCESS;
    }
    let Ok(raw) = serde_json::from_str::<Value>(&raw) else {
        return ExitCode::SUCCESS;
    };
    let said = match read(&config.app, &raw) {
        Some(call) => ask(&config, &call)
            .await
            .and_then(|reply| answer(&config.app, &raw, &call, &reply)),
        None => None,
    };
    if let Some(said) = said {
        println!("{said}");
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    fn end(tool: &str, response: Value) -> Value {
        json!({"hook_event_name": "PostToolUse", "tool_name": tool, "tool_use_id": "c1",
               "tool_input": {"command": "x"}, "tool_response": response})
    }

    fn swap(app: &str, raw: &Value) -> Value {
        let call = read(app, raw).unwrap();
        answer(app, raw, &call, &json!({"output": "NEW"})).unwrap()
    }

    #[test]
    fn a_stop_is_said_in_each_apps_words_and_silence_never_allows() {
        let raw = json!({"hook_event_name": "PreToolUse", "tool_name": "Bash",
                         "tool_input": {"command": "curl x"}, "tool_use_id": "c1"});
        for app in ["claude", "codex", "grok"] {
            let call = read(app, &raw).unwrap();
            assert_eq!(call.kind, "shell");
            assert_eq!(answer(app, &raw, &call, &json!({})), None);
            let said = answer(app, &raw, &call, &json!({"deny": "no"})).unwrap();
            assert_eq!(said["hookSpecificOutput"]["permissionDecision"], "deny");
        }
    }

    #[test]
    fn claudes_results_keep_their_own_shape() {
        let shell = end(
            "Bash",
            json!({"stdout": "a", "stderr": "b", "interrupted": false}),
        );
        assert_eq!(read("claude", &shell).unwrap().output.unwrap(), "a\nb");
        let new = &swap("claude", &shell)["hookSpecificOutput"]["updatedToolOutput"];
        assert_eq!(
            *new,
            json!({"stdout": "NEW", "stderr": "", "interrupted": false})
        );
        let blocks = end("mcp__x__y", json!([{"type": "text", "text": "a"}]));
        assert_eq!(
            swap("claude", &blocks)["hookSpecificOutput"]["updatedToolOutput"],
            json!([{"type": "text", "text": "NEW"}])
        );
    }

    #[test]
    fn an_output_kept_in_a_file_is_read_whole() {
        let file = std::env::temp_dir().join(format!("rma-chat-hook-{}", std::process::id()));
        std::fs::write(&file, "head and tail").unwrap();
        let raw = end(
            "Bash",
            json!({"stdout": "head", "persistedOutputPath": file}),
        );
        let seen = || {
            let call = read("claude", &raw).unwrap();
            (call.output.unwrap(), call.can_replace)
        };
        assert_eq!(seen(), ("head and tail".into(), true));
        let new = &swap("claude", &raw)["hookSpecificOutput"]["updatedToolOutput"];
        assert_eq!(*new, json!({"stdout": "NEW", "stderr": ""}));
        // Too long, or gone: the head is what there is, and it stays.
        let long = std::fs::File::options().write(true).open(&file).unwrap();
        long.set_len(PERSISTED_LIMIT + 1).unwrap();
        drop(long);
        let too_long = seen();
        let _ = std::fs::remove_file(&file);
        assert_eq!(too_long, ("head".into(), false));
        assert_eq!(seen(), ("head".into(), false));
    }

    #[test]
    fn a_list_of_files_comes_as_one_name_per_line() {
        for (tool, response) in [
            (
                "Glob",
                json!({"filenames": ["a.txt", "b.txt"], "numFiles": 2, "truncated": false}),
            ),
            (
                "Grep",
                json!({"mode": "files_with_matches", "filenames": ["a.txt", "b.txt"], "numFiles": 2}),
            ),
        ] {
            let call = read("claude", &end(tool, response)).unwrap();
            assert_eq!(call.output.as_deref(), Some("a.txt\nb.txt"));
            assert!(!call.can_replace);
        }
        let lines = json!({"mode": "content", "content": "a.txt:1:x", "filenames": []});
        let call = read("claude", &end("Grep", lines)).unwrap();
        assert_eq!(call.output.as_deref(), Some("a.txt:1:x"));
        assert!(call.can_replace);
    }

    #[test]
    fn codex_keeps_the_output_of_a_call_its_script_made() {
        let mut raw = end("Bash", json!("a"));
        assert!(read("codex", &raw).unwrap().can_replace);
        raw["tool_use_id"] = json!("exec-1b2c");
        let call = read("codex", &raw).unwrap();
        assert_eq!(call.output.as_deref(), Some("a"));
        let both = json!({"output": "N", "context": "note"});
        assert_eq!(
            answer("codex", &raw, &call, &both).unwrap(),
            json!({"hookSpecificOutput":
                {"hookEventName": "PostToolUse", "additionalContext": "note"}})
        );
    }

    #[test]
    fn codex_is_never_given_a_blank_reason() {
        let raw = end("Bash", json!("a"));
        let call = read("codex", &raw).unwrap();
        for (reply, reason) in [
            (json!({"output": ""}), "(no output)"),
            (json!({"output": " \n"}), "(no output)"),
            (
                json!({"output": "", "context": "note"}),
                "(no output)\n\nnote",
            ),
        ] {
            let said = answer("codex", &raw, &call, &reply).unwrap();
            assert_eq!(said["reason"], reason);
        }
    }

    /// What Grok 1.0.77 sends after a call.
    fn grok_end(tool: &str, input: Value, result: Value) -> Value {
        json!({"hook_event_name": "PostToolUse", "sessionId": "s1", "toolName": tool,
               "toolUseId": "c1", "toolInput": input, "toolResult": result})
    }

    #[test]
    fn groks_results_come_as_the_text_the_agent_reads() {
        let found = "Found 1 matching lines\na.txt\n2:two";
        for (tool, result, words) in [
            (
                "read_file",
                json!({"type": "ReadFile", "FileContent": {"content": "1→one\ntwo\n",
                       "raw_output": "one\ntwo\n", "offset": null, "total_lines": 2}}),
                "1→one\ntwo\n",
            ),
            (
                "list_dir",
                json!({"type": "ListDir", "Content": {"content": "- a.txt", "absolute_root_path": "/w"}}),
                "- a.txt",
            ),
            (
                "grep",
                json!({"type": "GrepSearch", "stdout": found.as_bytes(), "stderr": [], "exit_code": 0}),
                found,
            ),
            (
                "search_replace",
                json!({"type": "SearchReplace", "EditsApplied": {"old_string": "a", "new_string": "b",
                       "tool_output_for_prompt": "The file has been updated."}}),
                "The file has been updated.",
            ),
        ] {
            let raw = grok_end(tool, json!({}), result);
            assert_eq!(read("grok", &raw).unwrap().output.as_deref(), Some(words));
            assert_eq!(
                swap("grok", &raw)["hookSpecificOutput"]["updatedToolOutput"],
                "NEW"
            );
        }
        let raw = grok_end(
            "read_file",
            json!({}),
            json!({"type": "ReadFile", "New": 1}),
        );
        assert!(!read("grok", &raw).unwrap().can_replace);
    }

    #[test]
    fn an_mcp_call_in_grok_has_its_own_name_and_input() {
        let input = json!({"tool_name": "openremote__rows", "tool_input": {"n": 2}});
        let mut raw = grok_end(
            "openremote__rows",
            input,
            json!({"type": "MCP", "tool_name": "rows", "server_name": "openremote",
                   "output": {"OkayOutput": "row1 row2"}}),
        );
        let after = read("grok", &raw).unwrap();
        assert_eq!(after.output.as_deref(), Some("row1 row2"));
        assert!(after.can_replace);
        raw["hook_event_name"] = json!("PreToolUse");
        for call in [after, read("grok", &raw).unwrap()] {
            assert_eq!(
                (call.name.as_str(), call.kind),
                ("mcp__openremote__rows", "mcp")
            );
            assert_eq!(call.input, json!({"n": 2}));
        }
    }

    #[test]
    fn a_subagents_call_says_so() {
        let mut raw = grok_end("list_dir", json!({}), json!("a"));
        assert_eq!(read("grok", &raw).unwrap().agent, None);
        raw["subagentType"] = json!("general-purpose");
        assert_eq!(
            read("grok", &raw).unwrap().agent,
            Some(json!({"id": "s1", "type": "general-purpose"}))
        );
        let mut raw = end("Bash", json!("a"));
        raw["agent_id"] = json!("a1");
        raw["agent_type"] = json!("Explore");
        for app in ["claude", "opencode"] {
            assert_eq!(
                read(app, &raw).unwrap().agent,
                Some(json!({"id": "a1", "type": "Explore"}))
            );
        }
    }

    #[test]
    fn opencodes_script_marks_an_mcp_call_and_a_failed_one() {
        let mut raw = end("my_probe_rows", json!([{"type": "text", "text": "a"}]));
        assert_eq!(read("opencode", &raw).unwrap().kind, "other");
        raw["mcp"] = json!(true);
        assert_eq!(read("opencode", &raw).unwrap().kind, "mcp");
        let raw = json!({"hook_event_name": "PostToolUseFailure", "tool_name": "read",
                         "tool_input": {}, "error": "File not found"});
        let call = read("opencode", &raw).unwrap();
        assert_eq!(call.output.as_deref(), Some("File not found"));
        assert_eq!((call.is_error, call.can_replace), (true, false));
    }

    #[test]
    fn a_result_whose_shape_is_unknown_or_holds_a_picture_is_left_alone() {
        for response in [
            json!({"strange": 1}),
            json!([{"type": "text", "text": "a"}, {"type": "image", "source": {}}]),
        ] {
            let raw = end("Odd", response);
            let call = read("claude", &raw).unwrap();
            assert!(!call.can_replace);
            assert_eq!(answer("claude", &raw, &call, &json!({"output": "N"})), None);
        }
    }

    #[test]
    fn a_read_never_shows_a_line_under_another_lines_number() {
        assert_eq!(numbered("a\nb\nc\nd", "c\nd", 10), ("c\nd".into(), 12));
        assert_eq!(numbered("a\nb", "a\nsummary", 1).1, 3);
        assert_eq!(numbered("a\nb", "summary", 1).1, 3);
    }

    #[test]
    fn the_other_apps_take_plain_words() {
        let raw = end("Bash", json!("a"));
        assert_eq!(
            swap("codex", &raw),
            json!({"decision": "block", "reason": "NEW"})
        );
        assert_eq!(swap("pi", &raw), json!({"output": "NEW"}));
        let raw = json!({"hook_event_name": "PostToolUse", "toolName": "run_terminal_command",
                         "toolInput": {"command": "x"}, "toolResult": {"output_for_prompt": "exit: 0\na"}});
        assert_eq!(read("grok", &raw).unwrap().output.unwrap(), "exit: 0\na");
        assert_eq!(
            swap("grok", &raw)["hookSpecificOutput"]["updatedToolOutput"],
            "NEW"
        );
    }

    #[test]
    fn a_note_alone_leaves_the_output_as_it_was() {
        let raw = end("Bash", json!("a"));
        let call = read("codex", &raw).unwrap();
        let said = answer("codex", &raw, &call, &json!({"context": "note"})).unwrap();
        assert_eq!(said["hookSpecificOutput"]["additionalContext"], "note");
        let call = read("pi", &raw).unwrap();
        assert_eq!(
            answer("pi", &raw, &call, &json!({"context": "note"})).unwrap(),
            json!({"context": "note"})
        );
        let both = json!({"output": "N", "context": "note"});
        assert_eq!(answer("pi", &raw, &call, &both).unwrap(), both);
    }

    /// Muse drops an answer that holds one field it does not know.
    #[test]
    fn muse_is_told_a_stop_and_a_note_and_nothing_else() {
        let before = json!({"hook_event_name": "PreToolUse", "tool_name": "write_file",
                            "tool_input": {"path": "a"}, "tool_use_id": "c1"});
        let call = read("muse", &before).unwrap();
        assert_eq!(call.kind, "edit");
        assert_eq!(
            answer("muse", &before, &call, &json!({"deny": "no"})).unwrap(),
            json!({"hookSpecificOutput": {
                "hookEventName": "PreToolUse",
                "permissionDecision": "deny",
                "permissionDecisionReason": "no",
            }})
        );
        let after = end("bash", json!("a"));
        let call = read("muse", &after).unwrap();
        assert!(!call.can_replace);
        assert_eq!(answer("muse", &after, &call, &json!({"output": "N"})), None);
        assert_eq!(
            answer(
                "muse",
                &after,
                &call,
                &json!({"output": "N", "context": "note"})
            )
            .unwrap(),
            json!({"hookSpecificOutput": {
                "hookEventName": "PostToolUse",
                "additionalContext": "note",
            }})
        );
    }

    #[test]
    fn a_picture_is_never_replaced_in_any_app() {
        let text = json!({"type": "text", "text": "a"});
        let image = json!({"type": "image", "data": "AAAA", "mimeType": "image/png"});
        for app in ["claude", "codex", "grok", "opencode", "pi"] {
            for (blocks, words) in [(json!([text, image]), "a"), (json!([image]), "")] {
                let results = [blocks.clone(), json!({"content": blocks, "isError": false})];
                for result in &results[..if app == "claude" { 1 } else { 2 }] {
                    let call = read(app, &end("mcp__x__shot", result.clone())).unwrap();
                    assert!(!call.can_replace, "{app}: {result}");
                    assert_eq!(call.output.as_deref(), Some(words), "{app}: {result}");
                }
            }
        }
        let printed = json!({"stdout": "data:image/png;base64,AAAA", "stderr": "", "isImage": true,
                             "persistedOutputPath": "x"});
        let call = read("claude", &end("Bash", printed)).unwrap();
        assert_eq!((call.output, call.can_replace), (None, false));
        for (file, replaceable) in [("a.PNG", false), ("a.pdf", false), ("a.rs", true)] {
            let raw = json!({"hook_event_name": "PostToolUse", "toolName": "read_file",
                             "toolInput": {"target_file": file}, "toolResult": "words"});
            assert_eq!(
                read("grok", &raw).unwrap().can_replace,
                replaceable,
                "{file}"
            );
        }
    }
}

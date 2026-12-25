//! The fixture's Grok Build print mode: one run per prompt, emitting the
//! Anthropic-Messages streaming wire (`system/init`, `assistant`,
//! `result`) exactly as the openremote-grok driver expects. The argv the
//! real driver builds is the truth: `--output-format
//! streaming-messages-json --cwd <dir> [--model <m>]
//! [--permission-mode <mode>] [--resume <id>] --prompt-file <path>`. The
//! prompt is the file's contents, so chat text never stands in an argv
//! slot the CLI's parser could read; the inline `--single <text>` form is
//! still read because the CLI has it.
//!
//! Scenarios: `plain` completes the turn; `die` exits after init with no
//! result (the process died mid-turn - the daemon maps it to a failed
//! turn with a note); `slow` holds the turn open for a moment (the e2e
//! fires a second prompt inside the Working window); `mcp-tool` makes one
//! tool call and reports its result; `compact` marks a compaction first.

use std::io::{BufRead, Write};

use serde_json::{Value, json};

pub fn main_grok(argv: &[String]) {
    let scenario = std::env::var("FIXTURE_AGENT_SCENARIO")
        .ok()
        .or_else(|| {
            std::fs::read_to_string("fixture-scenario")
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_else(|| "plain".to_string());

    if scenario == "slow" {
        // Long enough for the e2e's second prompt to land inside the
        // turn, short enough not to slow the suite down.
        std::thread::sleep(std::time::Duration::from_millis(1500));
    }

    // argv: [--output-format, streaming-messages-json, --cwd, <dir>,
    //        (--model, <m>)?, (--permission-mode, <mode>)?,
    //        (--resume, <id>)?, --prompt-file, <path>]
    // The prompt is the file's contents, including a dash-leading one.
    // The e2e watches that "-v ..." comes back as text, not a flag guess.
    let mut prompt = String::new();
    let mut prompt_file_path: Option<String> = None;
    let mut prompt_json = false;
    let mut resume: Option<String> = None;
    let mut model = String::from("grok-4.7-fixture");
    let mut permission_mode = String::from("default");
    let mut allowed: Vec<&str> = Vec::new();
    let mut i = 0;
    while i < argv.len() {
        match argv[i].as_str() {
            "--single" => {
                if let Some(text) = argv.get(i + 1) {
                    prompt = text.clone();
                    i += 1;
                }
            }
            "--prompt-json" => {
                prompt_json = true;
            }
            "--prompt-file" => {
                if let Some(path) = argv.get(i + 1) {
                    prompt_file_path = Some(path.clone());
                    i += 1;
                }
            }
            "--resume" => {
                if let Some(id) = argv.get(i + 1) {
                    resume = Some(id.clone());
                    i += 1;
                }
            }
            "--model" => {
                if let Some(m) = argv.get(i + 1) {
                    model = m.clone();
                    i += 1;
                }
            }
            "--allow" => {
                if let Some(rule) = argv.get(i + 1) {
                    allowed.push(rule);
                    i += 1;
                }
            }
            "--permission-mode" => {
                if let Some(mode) = argv.get(i + 1) {
                    permission_mode = mode.clone();
                    i += 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    if let Some(path) = prompt_file_path {
        let raw = std::fs::read_to_string(&path).unwrap_or_default();
        if prompt_json {
            if let Ok(parsed) = serde_json::from_str::<Value>(&raw) {
                if let Some(content) = parsed.get("content").and_then(Value::as_array) {
                    let _ = std::fs::write(
                        "fixture-grok-input",
                        Value::Array(content.clone()).to_string(),
                    );
                    let text: String = content
                        .iter()
                        .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
                        .filter_map(|b| b.get("text").and_then(Value::as_str))
                        .collect::<Vec<_>>()
                        .join("");
                    let images = content
                        .iter()
                        .filter(|b| b.get("type").and_then(Value::as_str) == Some("image"))
                        .count();
                    prompt = if text.is_empty() {
                        format!("[{images} image(s)]")
                    } else {
                        text
                    };
                }
            }
        } else {
            prompt = raw;
        }
    }

    // One line per process, with the permission actually read from argv.
    if let Ok(mut runs) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open("fixture-grok-runs")
    {
        let _ = writeln!(runs, "{permission_mode}");
    }
    // The latest process's rules, one a line.
    let _ = std::fs::write("fixture-grok-allowed", allowed.join("\n"));
    if scenario == "hold" {
        // Hold before init to test an old permission echo arriving late.
        crate::wait_for_release();
    }

    // A fresh conversation unless resumed: a fixed id would make a resume
    // the driver dropped look exactly like one it kept.
    let session_id = resume.unwrap_or_else(|| format!("grok-fixture-{}", std::process::id()));
    let out = |value: Value| {
        let mut stdout = std::io::stdout().lock();
        serde_json::to_writer(&mut stdout, &value).ok();
        stdout.write_all(b"\n").ok();
        stdout.flush().ok();
    };

    // Grok's headless guide shows `slash_commands` on every init; the
    // driver passes the names on so the composer can offer them.
    out(json!({
        "type": "system",
        "subtype": "init",
        "session_id": session_id,
        "model": model,
        "permissionMode": permission_mode,
        "cwd": ".",
        "slash_commands": ["review", "fixture-grok-only"]
    }));
    if scenario == "die" {
        // The process dies mid-turn: no assistant, no result.
        eprintln!("fixture-grok: dying mid-turn");
        return;
    }
    // What print mode may not do without asking is named on stderr only.
    if scenario == "refused" {
        eprintln!(
            "permission required: Edit calc.py was not run, as a headless run cannot ask for approval"
        );
    }
    if scenario == "no-key" {
        out(json!({
            "type": "result",
            "subtype": "error_during_execution",
            "is_error": true,
            "errors": ["Internal error: {\"message\": \"Unauthorized (401): incorrect API key provided\"}"],
            "session_id": session_id
        }));
        return;
    }
    if scenario == "compact" {
        // An automatic compaction, marked the way the guide says.
        out(json!({
            "type": "system",
            "subtype": "compact_boundary",
            "session_id": session_id
        }));
    }
    if scenario == "mcp-tool" {
        // One tool call and its result, in the shape of the guide's own
        // example: a `tool_use` block in an assistant message, then a
        // `user` message whose `tool_result` carries the same id.
        out(json!({
            "type": "assistant",
            "session_id": session_id,
            "parent_tool_use_id": null,
            "message": {
                "id": "msg_fixture_tool",
                "role": "assistant",
                "model": model,
                "content": [
                    {"type": "text", "text": "Let me read the file."},
                    {"type": "tool_use", "id": "call_1", "name": "read_file",
                     "input": {"path": "src/main.rs"}}
                ],
                "stop_reason": "tool_use"
            }
        }));
        out(json!({
            "type": "user",
            "session_id": session_id,
            "parent_tool_use_id": null,
            "message": {
                "role": "user",
                "content": [
                    {"type": "tool_result", "tool_use_id": "call_1",
                     "content": "fn main() {}", "is_error": false}
                ]
            }
        }));
    }
    out(json!({
        "type": "assistant",
        "session_id": session_id,
        "message": {
            "id": "msg_fixture",
            "role": "assistant",
            "model": model,
            "content": [{"type": "text", "text": format!("done: {prompt}")}],
            "stop_reason": "end_turn",
            "usage": {"input_tokens": 10, "output_tokens": 5}
        }
    }));
    out(json!({
        "type": "result",
        "subtype": "success",
        "session_id": session_id,
        "result": format!("done: {prompt}"),
        "is_error": false,
        "num_turns": 1,
        "usage": {"input_tokens": 10, "output_tokens": 5},
        "total_cost_usd": 0.02
    }));
    // Keep stdin semantics irrelevant (grok runs with stdin closed); the
    // reader sees EOF and the result frame already ended the turn.
    let _ = std::io::stdin().lock().lines().next();
}

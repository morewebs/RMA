//! A user's MCP server, for the e2e that drives the daemon's bridge to one:
//! `fixture-agent mcp-server` speaks MCP over stdio as a strict server does.
//! Like the official Python SDK's, it refuses every request that comes
//! before the client has introduced itself (`initialize`, then
//! `notifications/initialized`), so a bridge that starts it again and
//! forwards a call without introducing the client first gets a refusal.
//!
//! Its tools: `echo` answers its `text`; `sleep` answers after `ms`
//! milliseconds, for a call that outlasts the bridge's limit. It ends when
//! its stdin closes.

use std::io::{BufRead, Write};

use serde_json::{Value, json};

pub fn main_mcp_server() {
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    let mut introduced = false;
    let mut ready = false;
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let method = message["method"].as_str().unwrap_or("");
        let Some(id) = message.get("id").cloned() else {
            if method == "notifications/initialized" && introduced {
                ready = true;
            }
            continue;
        };
        let reply = match method {
            "initialize" => {
                introduced = true;
                Ok(json!({
                    "protocolVersion": message["params"]["protocolVersion"].as_str().unwrap_or("2025-06-18"),
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": "fixture-mcp", "version": "1.0.0"},
                }))
            }
            _ if !ready => Err(json!({
                "code": -32600,
                "message": "Received request before initialization was complete",
            })),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({"tools": [
                {"name": "echo", "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}}},
                {"name": "sleep", "inputSchema": {"type": "object", "properties": {"ms": {"type": "integer"}}}},
            ]})),
            "tools/call" => {
                let args = &message["params"]["arguments"];
                match message["params"]["name"].as_str() {
                    Some("echo") => Ok(text(args["text"].as_str().unwrap_or(""))),
                    Some("sleep") => {
                        let ms = args["ms"].as_u64().unwrap_or(0);
                        std::thread::sleep(std::time::Duration::from_millis(ms));
                        Ok(text("slept"))
                    }
                    _ => Err(json!({"code": -32602, "message": "Unknown tool"})),
                }
            }
            _ => Err(json!({"code": -32601, "message": "Method not found"})),
        };
        let frame = match reply {
            Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
            Err(error) => json!({"jsonrpc": "2.0", "id": id, "error": error}),
        };
        if writeln!(out, "{frame}").is_err() || out.flush().is_err() {
            break;
        }
    }
}

fn text(text: &str) -> Value {
    json!({"content": [{"type": "text", "text": text}]})
}

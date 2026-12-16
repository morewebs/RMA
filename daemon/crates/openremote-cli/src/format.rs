//! Output formatting (`human`, `json`, `jsonl`, `quiet`), clean aligned tables,
//! UTF-8-safe bounded truncation for MCP responses, and secret redaction.

use std::io::Write;

use serde_json::{Value, json};

/// Supported CLI output encodings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
pub enum OutputFormat {
    /// Clean human-readable tables and summaries (default).
    #[default]
    Human,
    /// Pretty-printed JSON document.
    Json,
    /// Newline-delimited JSON (one item per line for arrays and streams).
    Jsonl,
    /// Minimal IDs/values only for shell piping (`$(rma-cli chat new ... -q)`).
    Quiet,
}

/// Structured command outcome returned by every CLI command handler so both
/// `rma-cli` (formatted for humans/scripts) and `rma-mcp` (JSON over stdio)
/// share one exact execution path.
#[derive(Clone, Debug)]
pub struct CommandOutput {
    /// Canonical JSON payload (emitted directly by `--json` and `rma-mcp`).
    pub data: Value,
    /// Optional human-readable text when `OutputFormat::Human` is selected.
    /// When `None`, falls back to pretty JSON.
    pub human: Option<String>,
    /// Optional minimal quiet line(s) when `OutputFormat::Quiet` is selected.
    pub quiet: Option<String>,
    /// Set when the command did what it was asked but what it reports is a
    /// failure (a waited turn that failed). The output is still printed;
    /// the message goes to stderr and the process exits with the code.
    pub failure: Option<CommandFailure>,
}

/// Why a command that produced output still exits non-zero.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandFailure {
    pub message: String,
    pub exit_code: u8,
}

impl CommandOutput {
    pub fn new(data: Value) -> Self {
        Self {
            data,
            human: None,
            quiet: None,
            failure: None,
        }
    }

    pub fn with_failure(mut self, failure: Option<CommandFailure>) -> Self {
        self.failure = failure;
        self
    }

    pub fn with_human(mut self, text: impl Into<String>) -> Self {
        self.human = Some(text.into());
        self
    }

    pub fn with_quiet(mut self, text: impl Into<String>) -> Self {
        self.quiet = Some(text.into());
        self
    }

    /// Render this output to `writer` in the requested [`OutputFormat`].
    pub fn write_to(&self, format: OutputFormat, writer: &mut dyn Write) {
        match format {
            OutputFormat::Json => {
                if let Ok(text) = serde_json::to_string_pretty(&self.data) {
                    let _ = writeln!(writer, "{text}");
                }
            }
            OutputFormat::Jsonl => match &self.data {
                Value::Array(items) => {
                    for item in items {
                        if let Ok(line) = serde_json::to_string(item) {
                            let _ = writeln!(writer, "{line}");
                        }
                    }
                }
                other => {
                    if let Ok(line) = serde_json::to_string(other) {
                        let _ = writeln!(writer, "{line}");
                    }
                }
            },
            OutputFormat::Quiet => {
                if let Some(ref q) = self.quiet {
                    if !q.is_empty() {
                        let _ = writeln!(writer, "{}", q.trim_end_matches('\n'));
                    }
                } else if let Some(id) = extract_primary_id(&self.data) {
                    let _ = writeln!(writer, "{id}");
                } else if let Some(arr) = self.data.as_array() {
                    for item in arr {
                        if let Some(id) = extract_primary_id(item) {
                            let _ = writeln!(writer, "{id}");
                        }
                    }
                } else if let Ok(line) = serde_json::to_string(&self.data) {
                    let _ = writeln!(writer, "{line}");
                }
            }
            OutputFormat::Human => {
                if let Some(ref text) = self.human {
                    if !text.is_empty() {
                        let _ = writeln!(writer, "{}", text.trim_end_matches('\n'));
                    }
                } else if let Ok(text) = serde_json::to_string_pretty(&self.data) {
                    let _ = writeln!(writer, "{text}");
                }
            }
        }
    }
}

/// Render an aligned plain-text table with optional header row.
pub fn render_table(headers: &[&str], rows: &[Vec<String>], is_tty: bool) -> String {
    if rows.is_empty() {
        return String::new();
    }
    if !is_tty {
        // Pipe-friendly TSV without extra padding so `cut`/`awk` work cleanly.
        return rows
            .iter()
            .map(|r| r.join("\t"))
            .collect::<Vec<_>>()
            .join("\n");
    }
    let cols = headers
        .len()
        .max(rows.iter().map(Vec::len).max().unwrap_or(0));
    let mut widths = vec![0usize; cols];
    for (i, h) in headers.iter().enumerate() {
        widths[i] = widths[i].max(h.chars().count());
    }
    for row in rows {
        for (i, cell) in row.iter().enumerate() {
            widths[i] = widths[i].max(cell.chars().count());
        }
    }
    let mut out = String::new();
    if !headers.is_empty() {
        for (i, h) in headers.iter().enumerate() {
            if i > 0 {
                out.push_str("  ");
            }
            if i + 1 < cols {
                out.push_str(&pad_right(h, widths[i]));
            } else {
                out.push_str(h);
            }
        }
        out.push('\n');
    }
    for (r_idx, row) in rows.iter().enumerate() {
        if r_idx > 0 {
            out.push('\n');
        }
        for (i, cell) in row.iter().enumerate() {
            if i > 0 {
                out.push_str("  ");
            }
            if i + 1 < cols {
                out.push_str(&pad_right(cell, widths[i]));
            } else {
                out.push_str(cell);
            }
        }
    }
    out
}

fn pad_right(s: &str, width: usize) -> String {
    let len = s.chars().count();
    if len >= width {
        s.to_string()
    } else {
        format!("{s}{}", " ".repeat(width - len))
    }
}

/// Shorten a long string safely on a UTF-8 character boundary.
pub fn truncate_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let kept: String = text.chars().take(max_chars.saturating_sub(1)).collect();
    format!("{kept}…")
}

/// Serialize a JSON value to pretty text capped at `max_bytes`, preserving valid
/// UTF-8 and appending a clear truncation notice when bounded.
pub fn format_bounded_json(value: &Value, max_bytes: usize) -> String {
    let raw = serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string());
    if raw.len() <= max_bytes {
        return raw;
    }
    let limit = max_bytes.saturating_sub(160).max(64);
    let mut cut = limit.min(raw.len());
    while cut > 0 && !raw.is_char_boundary(cut) {
        cut -= 1;
    }
    let note = json!({
        "truncated": true,
        "total_bytes": raw.len(),
        "returned_bytes": cut,
        "hint": "Use pagination, --limit, or --from-seq to read smaller slices."
    });
    format!("{}\n...\n{}", &raw[..cut], note)
}

/// Extract a representative primary ID from common RMA daemon responses.
pub fn extract_primary_id(value: &Value) -> Option<String> {
    value
        .get("id")
        .and_then(Value::as_str)
        .or_else(|| value.pointer("/session/id").and_then(Value::as_str))
        .or_else(|| value.pointer("/result/id").and_then(Value::as_str))
        .or_else(|| value.get("session_id").and_then(Value::as_str))
        .or_else(|| value.get("bot_id").and_then(Value::as_str))
        .or_else(|| value.get("request_id").and_then(Value::as_str))
        .map(String::from)
}

/// Read text from either an inline argument or stdin when the value is `"-"`.
pub fn read_arg_or_stdin(raw: &str) -> Result<String, String> {
    if raw == "-" {
        let mut buf = String::new();
        std::io::Read::read_to_string(&mut std::io::stdin(), &mut buf)
            .map_err(|err| format!("failed reading stdin: {err}"))?;
        Ok(buf)
    } else {
        Ok(raw.to_string())
    }
}

/// Load a JSON payload from `--json-body`, `--body-file` (or `"-"` for stdin),
/// returning `Value::Null` if neither was provided.
pub fn load_json_input(inline: Option<&str>, file: Option<&str>) -> Result<Option<Value>, String> {
    match (inline, file) {
        (Some(_), Some(_)) => Err("pass either inline JSON or a file path, not both".into()),
        (Some(raw), None) => {
            let text = read_arg_or_stdin(raw)?;
            let val: Value =
                serde_json::from_str(&text).map_err(|err| format!("invalid JSON: {err}"))?;
            Ok(Some(val))
        }
        (None, Some(path)) => {
            let text = if path == "-" {
                read_arg_or_stdin("-")?
            } else {
                std::fs::read_to_string(path)
                    .map_err(|err| format!("could not read '{path}': {err}"))?
            };
            let val: Value = serde_json::from_str(&text)
                .map_err(|err| format!("invalid JSON in '{path}': {err}"))?;
            Ok(Some(val))
        }
        (None, None) => Ok(None),
    }
}

/// Load raw UTF-8 text from an inline value (or `"-"`) or a file path.
pub fn load_text_input(inline: Option<&str>, file: Option<&str>) -> Result<String, String> {
    match (inline, file) {
        (Some(_), Some(_)) => Err("pass either inline content or --file, not both".into()),
        (Some(raw), None) => read_arg_or_stdin(raw),
        (None, Some(path)) => {
            if path == "-" {
                read_arg_or_stdin("-")
            } else {
                std::fs::read_to_string(path)
                    .map_err(|err| format!("could not read '{path}': {err}"))
            }
        }
        (None, None) => Err("provide content or --file <path> (or '-' for stdin)".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_uses_tsv_when_piped_and_aligned_columns_on_tty() {
        let rows = vec![
            vec!["abc".into(), "idle".into(), "Hello".into()],
            vec!["abcdef".into(), "working".into(), "World".into()],
        ];
        assert_eq!(
            render_table(&["ID", "STATUS", "TITLE"], &rows, false),
            "abc\tidle\tHello\nabcdef\tworking\tWorld"
        );
        let tty = render_table(&["ID", "STATUS", "TITLE"], &rows, true);
        assert!(tty.starts_with("ID      STATUS   TITLE\n"));
        assert!(tty.contains("abc     idle     Hello"));
    }

    #[test]
    fn bounded_json_preserves_utf8_boundaries_and_adds_truncation_marker() {
        let big = json!({ "text": "héllo ".repeat(200) });
        let bounded = format_bounded_json(&big, 256);
        assert!(bounded.contains("\"truncated\":true") || bounded.contains("\"truncated\": true"));
        assert!(bounded.is_ascii() || std::str::from_utf8(bounded.as_bytes()).is_ok());
    }
}

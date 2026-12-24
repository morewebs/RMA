//! A plugin tool's answer, held to a size an agent can take in. One that is
//! longer is saved whole beside the chat's own events, so it goes with the
//! chat, and the agent is given its beginning and the file.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use openremote_core::SessionId;
use openremote_core::fsx;
use openremote_core::store::session_dir;
use serde_json::{Value, json};

/// The most text of one answer an agent is given, in characters.
const RESULT_CHARS: usize = 32_000;
const FOLDER: &str = "tool-results";
/// Answers kept for a chat, the newest ones.
const FILES: usize = 20;

pub fn folder(data_dir: &Path, chat: &SessionId) -> PathBuf {
    session_dir(data_dir, chat).join(FOLDER)
}

/// The text of a content block: its own, or that of the file it embeds.
fn text_of(block: &Value) -> Option<&str> {
    match block.get("type").and_then(Value::as_str) {
        Some("text") => block.get("text")?.as_str(),
        Some("resource") => block.pointer("/resource/text")?.as_str(),
        _ => None,
    }
}

fn set_text(block: &mut Value, text: String) {
    let at = if block.get("resource").is_some() {
        "/resource/text"
    } else {
        "/text"
    };
    if let Some(field) = block.pointer_mut(at) {
        *field = json!(text);
    }
}

/// `result` as the agent is given it. Pictures and whether it is an error
/// stay as they are. Structured content that is too long is saved and left
/// out, never cut: half of it would not parse. An answer that cannot be
/// saved is passed on whole.
pub fn bounded(result: Value, dir: &Path, tool: &str) -> Value {
    let texts: Vec<&str> = result
        .get("content")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(text_of)
        .collect();
    let chars: usize = texts.iter().map(|text| text.chars().count()).sum();
    let structured = result
        .get("structuredContent")
        .map(Value::to_string)
        .filter(|json| json.chars().count() > RESULT_CHARS);
    if chars <= RESULT_CHARS && structured.is_none() {
        return result;
    }
    let mut notes = Vec::new();
    let saved = (|| {
        if chars > RESULT_CHARS {
            let path = save(dir, tool, "txt", &texts.join("\n\n"))?;
            notes.push(format!(
                "This answer is {chars} characters long; its first {RESULT_CHARS} follow. All of it is in {}: search that file or read the part you need, or call {tool} again for less.",
                path.display()
            ));
        }
        if let Some(json) = &structured {
            let path = save(dir, tool, "json", json)?;
            notes.push(format!(
                "The structured data of this answer is in {}.",
                path.display()
            ));
        }
        std::io::Result::Ok(())
    })();
    if let Err(e) = saved {
        eprintln!("plugins: an answer of {tool} is passed on whole, it could not be saved: {e}");
        return result;
    }
    let mut result = result;
    if structured.is_some() {
        if let Some(fields) = result.as_object_mut() {
            fields.remove("structuredContent");
        }
    }
    let mut blocks = match result.get_mut("content").map(Value::take) {
        Some(Value::Array(blocks)) => blocks,
        _ => Vec::new(),
    };
    let mut room = RESULT_CHARS;
    blocks.retain_mut(|block| {
        let Some(text) = text_of(block) else {
            return true;
        };
        let length = text.chars().count();
        if length > room {
            let start: String = text.chars().take(room).collect();
            set_text(block, start);
        }
        let shown = room > 0 || length == 0;
        room = room.saturating_sub(length);
        shown
    });
    // Before the text: an App with a limit of its own keeps the beginning.
    blocks.insert(0, json!({"type": "text", "text": notes.join("\n")}));
    result["content"] = Value::Array(blocks);
    result
}

fn save(dir: &Path, tool: &str, kind: &str, text: &str) -> std::io::Result<PathBuf> {
    // Not made with its parents: a chat deleted meanwhile stays deleted.
    match fs::create_dir(dir) {
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(e),
        _ => fsx::create_private_dir(dir)?,
    }
    let name: String = tool
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '-'
            }
        })
        .take(64)
        .collect();
    let path = dir.join(format!("{name}-{}.{kind}", uuid::Uuid::new_v4().simple()));
    fsx::write_private(&path, text.as_bytes())?;
    make_room(dir, &path);
    Ok(path)
}

/// Keep the newest answers, `newest` above all.
fn make_room(dir: &Path, newest: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(SystemTime, PathBuf)> = entries
        .flatten()
        .filter(|entry| entry.path() != newest)
        .filter_map(|entry| Some((entry.metadata().ok()?.modified().ok()?, entry.path())))
        .collect();
    files.sort_by(|a, b| b.cmp(a));
    for (_, path) in files.into_iter().skip(FILES - 1) {
        let _ = fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved_path(result: &Value) -> PathBuf {
        let note = result["content"][0]["text"].as_str().unwrap();
        let start = note.find(" is in ").unwrap() + " is in ".len();
        let end = note[start..].find(": search").unwrap() + start;
        PathBuf::from(&note[start..end])
    }

    #[test]
    fn a_long_answer_is_shortened_and_the_whole_of_it_is_in_a_file() {
        let data = tempfile::tempdir().unwrap();
        let dir = data.path().join(FOLDER);
        let (one, two) = ("é".repeat(RESULT_CHARS - 10), "b".repeat(50));
        let picture = json!({"type": "image", "data": "x".repeat(90_000), "mimeType": "image/png"});
        let result = bounded(
            json!({
                "content": [{"type": "text", "text": one}, picture, {"type": "text", "text": two}, {"type": "text", "text": "last"}],
                "structuredContent": {"rows": 2},
                "isError": true,
            }),
            &dir,
            "notes__find",
        );
        let content = result["content"].as_array().unwrap();
        assert_eq!(content.len(), 4, "the block with no room is gone");
        assert_eq!(content[1]["text"], one);
        assert_eq!(content[2], picture);
        assert_eq!(content[3]["text"], "b".repeat(10));
        assert_eq!(result["isError"], true);
        assert_eq!(result["structuredContent"], json!({"rows": 2}));
        let path = saved_path(&result);
        assert!(path.starts_with(&dir));
        assert_eq!(
            fs::read_to_string(path).unwrap(),
            format!("{one}\n\n{two}\n\nlast")
        );
    }

    #[test]
    fn structured_data_is_saved_whole_and_never_cut() {
        let data = tempfile::tempdir().unwrap();
        let dir = data.path().join(FOLDER);
        let rows = json!({"rows": vec!["row"; 9_000]});
        let result = bounded(
            json!({"content": [{"type": "text", "text": "9000 rows"}], "structuredContent": rows}),
            &dir,
            "notes__find",
        );
        assert!(result.get("structuredContent").is_none());
        assert_eq!(result["content"][1]["text"], "9000 rows");
        let file = fs::read_dir(&dir).unwrap().next().unwrap().unwrap().path();
        let read: Value = serde_json::from_str(&fs::read_to_string(file).unwrap()).unwrap();
        assert_eq!(read, rows);
    }

    #[test]
    fn what_fits_or_cannot_be_saved_passes_as_it_is_and_files_do_not_pile_up() {
        let data = tempfile::tempdir().unwrap();
        let dir = data.path().join(FOLDER);
        let small = json!({"content": [{"type": "text", "text": "ok"}]});
        assert_eq!(bounded(small.clone(), &dir, "t"), small);
        assert!(!dir.exists());
        let long = json!({"content": [{"type": "text", "text": "a".repeat(RESULT_CHARS + 1)}]});
        // The chat's folder is gone: nothing brings it back.
        let gone = data.path().join("deleted").join(FOLDER);
        assert_eq!(bounded(long.clone(), &gone, "t"), long);
        assert!(!gone.exists());
        for _ in 0..FILES + 5 {
            let result = bounded(long.clone(), &dir, "t");
            assert!(saved_path(&result).is_file(), "the newest is kept");
        }
        assert_eq!(fs::read_dir(&dir).unwrap().count(), FILES);
    }
}

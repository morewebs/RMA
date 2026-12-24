//! Read.

use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use base64::Engine as _;
use serde_json::{Value, json};

use super::disk::{Fence, Stop, explain};
use super::state::{Hash, hash};
use super::{near, picture, text};
use crate::paths::show;
use crate::project;

const MOST_LINES: usize = 2_000;
const MOST_CHARS: usize = 60_000;
/// Files up to this size can be edited; longer ones are read as a stream.
pub(super) const MOST_WHOLE: u64 = 50 * 1024 * 1024;

pub(super) struct Window {
    pub offset: Option<usize>,
    pub limit: Option<usize>,
}

#[derive(Default)]
pub(super) struct Page {
    pub content: Vec<Value>,
    /// The folder the file is in, or the folder itself.
    pub folder: PathBuf,
    /// What the agent now knows: the file and its contents.
    pub saw: Option<Hash>,
    /// The file as project rules, in case that is what it is.
    pub words: Option<PathBuf>,
}

fn block(text: String) -> Value {
    json!({ "type": "text", "text": text })
}

pub(super) fn read(
    path: &Path,
    real: &Path,
    window: &Window,
    fence: &Fence,
    stop: &Stop,
) -> Result<Page, String> {
    let meta = match fs::metadata(real) {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(near::missing(path, fence, stop));
        }
        Err(error) => return Err(explain(path, &error)),
    };
    if meta.is_dir() {
        return Ok(Page {
            content: vec![block(list_folder(path, real, fence)?)],
            folder: real.to_path_buf(),
            ..Page::default()
        });
    }
    if !meta.is_file() {
        return Err(format!("{} is a device or pipe, not a file.", show(path)));
    }
    let folder = real.parent().unwrap_or(real).to_path_buf();
    if meta.len() > MOST_WHOLE {
        let text = read_long(path, real, meta.len(), window, stop)?;
        return Ok(Page {
            content: vec![block(text)],
            folder,
            ..Page::default()
        });
    }
    let bytes = fs::read(real).map_err(|error| explain(path, &error))?;
    let content = if bytes.is_empty() {
        vec![block(format!("{} is empty.", show(path)))]
    } else if let Some(format) = picture::kind(&bytes) {
        let shown = picture::show(&bytes, format)
            .map_err(|why| format!("{} ({}): {why}", show(path), text::size(meta.len())))?;
        vec![
            block(format!("{}: {}", show(path), shown.about)),
            shown.block,
        ]
    } else if let Some(decoded) = text::decode(&bytes) {
        let notebook = path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("ipynb"));
        let cells = (notebook && window.offset.is_none())
            .then(|| read_notebook(path, &decoded.text))
            .flatten();
        match cells {
            Some(content) => content,
            None => {
                let mut page = page(path, &decoded.text, window)?;
                if let Some(note) = decoded.encoding.note() {
                    page.push_str(&format!("\n({note})\n"));
                }
                vec![block(page)]
            }
        }
    } else {
        vec![block(format!(
            "{} is a binary file ({}, {}), so there is no text to show.",
            show(path),
            binary_kind(&bytes, path),
            text::size(meta.len())
        ))]
    };
    // Only Markdown is ever taken for rules.
    let words = path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
        .then(|| project::root_of(&folder))
        .flatten()
        .map(|root| project::words_key(&root, &bytes));
    Ok(Page {
        content,
        folder,
        saw: Some(hash(&bytes)),
        words,
    })
}

fn page(path: &Path, whole: &str, window: &Window) -> Result<String, String> {
    let lines = text::lines(whole);
    let first = window.offset.unwrap_or(1).max(1);
    if first > lines.len() {
        return Err(format!(
            "{} has {} lines, so offset {first} is past its end.",
            show(path),
            lines.len()
        ));
    }
    let most = window.limit.unwrap_or(MOST_LINES).clamp(1, MOST_LINES);
    let mut out = String::new();
    let mut chars = 0;
    let mut last = first - 1;
    for (at, line) in lines.iter().enumerate().skip(first - 1).take(most) {
        let line = text::numbered(at + 1, line);
        chars += line.chars().count();
        if chars > MOST_CHARS && last >= first {
            break;
        }
        out.push_str(&line);
        last = at + 1;
    }
    if last < lines.len() {
        out.push_str(&format!(
            "\n(Lines {first} to {last} of {}. To continue, Read again with offset {}.)\n",
            lines.len(),
            last + 1
        ));
    }
    Ok(out)
}

/// A window of a file too long to hold: only the lines asked for are kept.
fn read_long(
    path: &Path,
    real: &Path,
    size: u64,
    window: &Window,
    stop: &Stop,
) -> Result<String, String> {
    let fail = |error: std::io::Error| explain(path, &error);
    let mut head = Vec::new();
    File::open(real)
        .and_then(|file| file.take(8192).read_to_end(&mut head))
        .map_err(fail)?;
    if head.contains(&0) {
        return Ok(format!(
            "{} is a binary file ({}, {}), so there is no text to show.",
            show(path),
            binary_kind(&head, path),
            text::size(size)
        ));
    }
    let until = Instant::now() + Duration::from_secs(20);
    let mut reader = BufReader::with_capacity(1 << 20, File::open(real).map_err(fail)?);
    let first = window.offset.unwrap_or(1).max(1);
    let most = window.limit.unwrap_or(MOST_LINES).clamp(1, MOST_LINES);
    // A character takes at most four bytes.
    let keep = text::LINE_CHARS * 4 + 4;
    let (mut out, mut chars) = (String::new(), 0);
    let mut number = 1;
    let mut line: Vec<u8> = Vec::new();
    let mut length = 0_usize;
    let mut ended = false;
    let mut last = first - 1;
    while !ended {
        if stop.is_set() || Instant::now() > until {
            return Err(format!(
                "{} is {} and line {first} was not reached in 20 seconds. Grep finds text in it faster.",
                show(path),
                text::size(size)
            ));
        }
        let buffer = reader.fill_buf().map_err(fail)?;
        let end = buffer.iter().position(|b| *b == b'\n');
        let part = &buffer[..end.unwrap_or(buffer.len())];
        ended = buffer.is_empty();
        if number >= first {
            line.extend_from_slice(&part[..part.len().min(keep.saturating_sub(line.len()))]);
        }
        length += part.len();
        let used = part.len() + usize::from(end.is_some());
        reader.consume(used);
        if end.is_none() && !(ended && length > 0) {
            continue;
        }
        if number >= first {
            let shown = String::from_utf8_lossy(&line);
            let shown = shown.trim_end_matches('\r');
            let row = match text::cut(shown, text::LINE_CHARS) {
                (_, None) => text::numbered(number, shown),
                (shown, Some(_)) => {
                    format!(
                        "{number:>6}\t{shown}... [line cut: {} in all]\n",
                        text::size(length as u64)
                    )
                }
            };
            chars += row.chars().count();
            if chars > MOST_CHARS && last >= first {
                ended = false;
                break;
            }
            out.push_str(&row);
            last = number;
            if last + 1 - first == most {
                break;
            }
        }
        number += 1;
        line.clear();
        length = 0;
    }
    if last < first {
        return Err(format!("{} ends before line {first}.", show(path)));
    }
    out.push_str(&format!(
        "\n(Lines {first} to {last} of a {} file, too long to count or to change with Edit. ",
        text::size(size)
    ));
    out.push_str(&if ended {
        "This is its end.)\n".to_string()
    } else {
        format!("To continue, Read again with offset {}.)\n", last + 1)
    });
    Ok(out)
}

fn list_folder(path: &Path, real: &Path, fence: &Fence) -> Result<String, String> {
    const MOST: usize = 200;
    let entries = fs::read_dir(real).map_err(|error| explain(path, &error))?;
    let mut rows: Vec<(bool, String, u64)> = entries
        .flatten()
        .filter(|entry| !fence.hides(&entry.path()))
        .map(|entry| {
            let meta = fs::metadata(entry.path()).ok();
            let folder = meta.as_ref().is_some_and(fs::Metadata::is_dir);
            let name = entry.file_name().to_string_lossy().into_owned();
            (!folder, name, meta.map_or(0, |meta| meta.len()))
        })
        .collect();
    rows.sort();
    let mut out = format!("{} is a folder", show(path));
    if rows.is_empty() {
        out.push_str(", and it is empty.");
        return Ok(out);
    }
    out.push_str(&format!(" with {} entries:\n", rows.len()));
    for (file, name, size) in rows.iter().take(MOST) {
        out.push_str(&if *file {
            format!("{name}  ({})\n", text::size(*size))
        } else {
            format!("{name}/\n")
        });
    }
    if rows.len() > MOST {
        out.push_str(&format!(
            "({} more are not shown. Use Glob to find files by name.)\n",
            rows.len() - MOST
        ));
    }
    Ok(out)
}

/// A notebook as cells and their output, or `None` when it is not one.
fn read_notebook(path: &Path, raw: &str) -> Option<Vec<Value>> {
    const MOST_OUTPUT: usize = 4_000;
    const MOST_PICTURES: usize = 5;
    let notebook: Value = serde_json::from_str(raw).ok()?;
    let cells = notebook.get("cells")?.as_array()?;
    let mut out = format!("{}: notebook with {} cells\n", show(path), cells.len());
    let mut pictures = Vec::new();
    let mut chars = out.len();
    let mut cut_at = None;
    for (index, cell) in cells.iter().enumerate() {
        let kind = cell["cell_type"].as_str().unwrap_or("raw");
        let mut part = format!(
            "\n<cell {} {kind}>\n{}\n",
            index + 1,
            joined(&cell["source"]).trim_end()
        );
        for output in cell["outputs"].as_array().into_iter().flatten() {
            let data = &output["data"];
            let text = if output.get("ename").is_some() {
                format!(
                    "{}: {}",
                    joined(&output["ename"]),
                    joined(&output["evalue"])
                )
            } else if output.get("text").is_some() {
                joined(&output["text"])
            } else {
                joined(&data["text/plain"])
            };
            if !text.trim().is_empty() {
                let (shown, all) = text::cut(text.trim_end(), MOST_OUTPUT);
                part.push_str(&format!("<output>\n{shown}\n"));
                if let Some(all) = all {
                    part.push_str(&format!("[output cut: {all} characters in all]\n"));
                }
            }
            for name in ["image/png", "image/jpeg"] {
                if data.get(name).is_none() {
                    continue;
                }
                let shown = (pictures.len() < MOST_PICTURES)
                    .then(|| notebook_picture(&joined(&data[name])))
                    .flatten();
                match shown {
                    Some(shown) => {
                        pictures.push(shown.block);
                        part.push_str(&format!("<output>\n[picture {} below]\n", pictures.len()));
                    }
                    None => part.push_str("<output>\n[a picture, not shown]\n"),
                }
            }
        }
        chars += part.chars().count();
        if chars > MOST_CHARS && index > 0 {
            cut_at = Some(index);
            break;
        }
        out.push_str(&part);
    }
    if let Some(index) = cut_at {
        out.push_str(&format!("\n(Cells 1 to {index} of {}.)\n", cells.len()));
    }
    out.push_str("\n(This is how the notebook looks. Edit works on the file's JSON: Read it with offset 1 to see that.)\n");
    let mut content = vec![block(out)];
    content.extend(pictures);
    Some(content)
}

fn notebook_picture(data: &str) -> Option<picture::Picture> {
    let data: String = data.split_whitespace().collect();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .ok()?;
    picture::show(&bytes, picture::kind(&bytes)?).ok()
}

/// Notebooks hold text as one string or as a list of lines.
fn joined(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts.iter().filter_map(Value::as_str).collect(),
        _ => String::new(),
    }
}

fn binary_kind(bytes: &[u8], path: &Path) -> String {
    let known: [(&[u8], &str); 14] = [
        (b"%PDF", "PDF document"),
        (b"PK\x03\x04", "ZIP archive or Office document"),
        (b"\x1f\x8b", "gzip archive"),
        (b"7z\xBC\xAF", "7-Zip archive"),
        (b"Rar!", "RAR archive"),
        (b"SQLite format 3", "SQLite database"),
        (b"\x7fELF", "Linux program"),
        (b"MZ", "Windows program"),
        (b"\xCF\xFA\xED\xFE", "macOS program"),
        (b"\xCA\xFE\xBA\xBE", "macOS program or Java class"),
        (b"\0asm", "WebAssembly module"),
        (b"\0\0\x01\0", "icon"),
        (b"ID3", "MP3 audio"),
        (b"wOF2", "font"),
    ];
    known
        .iter()
        .find(|(magic, _)| bytes.starts_with(magic))
        .map(|(_, name)| (*name).to_string())
        .or_else(|| {
            path.extension()
                .map(|ext| format!(".{}", ext.to_string_lossy()))
        })
        .unwrap_or_else(|| "unknown kind".into())
}

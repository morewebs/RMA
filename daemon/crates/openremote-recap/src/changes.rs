use std::hash::{BuildHasher, RandomState};

use serde_json::Value;

const DIFF_MAX_BYTES: usize = 200 * 1024;
const DIFF_MAX_LINES: usize = 4000;
const DIFF_MAX_CELLS: usize = 1_000_000;
const MAX_CHANGES: usize = 256;

pub(crate) struct Change {
    pub file: u64,
    pub added: u32,
    pub removed: u32,
}

pub(crate) fn count_changes(input: &Value, hash: &RandomState) -> Vec<Change> {
    fn text<'a>(v: &'a Value, keys: &[&str]) -> Option<&'a str> {
        keys.iter()
            .find_map(|key| v.get(key).and_then(Value::as_str))
    }
    let change = |path: &str, (added, removed)| {
        (!path.is_empty() && (added != 0 || removed != 0)).then(|| Change {
            file: hash.hash_one(path),
            added,
            removed,
        })
    };
    if let Some(changes) = input.get("changes").and_then(Value::as_array) {
        return changes
            .iter()
            .take(MAX_CHANGES)
            .filter_map(|patch| {
                let path = text(patch, &["path"])?;
                let diff = text(patch, &["diff"])?;
                change(path, patch_counts(diff))
            })
            .collect();
    }
    let Some(path) = text(input, &["file_path", "path", "TargetFile"]) else {
        return Vec::new();
    };
    let before = |v| text(v, &["old_string", "oldText"]);
    let after = |v| text(v, &["new_string", "newText"]);
    let counts = if let Some(content) = text(input, &["content", "CodeContent"]) {
        (lines(content).count() as u32, 0)
    } else if let Some(edits) = input.get("edits").and_then(Value::as_array) {
        edits
            .iter()
            .take(MAX_CHANGES)
            .fold((0_u32, 0_u32), |(a, r), edit| {
                let (added, removed) = line_diff(
                    before(edit).unwrap_or_default(),
                    after(edit).unwrap_or_default(),
                );
                (a.saturating_add(added), r.saturating_add(removed))
            })
    } else if let (Some(old), Some(new)) = (before(input), after(input)) {
        line_diff(old, new)
    } else {
        return Vec::new();
    };
    change(path, counts).into_iter().collect()
}

fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.split_terminator('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
}

fn line_diff(old: &str, new: &str) -> (u32, u32) {
    if old == new {
        return (0, 0);
    }
    let (a, b) = (lines(old).count(), lines(new).count());
    if old.len() + new.len() > DIFF_MAX_BYTES || a + b > DIFF_MAX_LINES || a * b > DIFF_MAX_CELLS {
        return (b as u32, a as u32);
    }
    let new: Vec<&str> = lines(new).collect();
    let (mut prev, mut next) = (vec![0_u32; b + 1], vec![0_u32; b + 1]);
    for old in lines(old) {
        for (j, new) in new.iter().enumerate() {
            next[j + 1] = if old == *new {
                prev[j] + 1
            } else {
                prev[j + 1].max(next[j])
            };
        }
        std::mem::swap(&mut prev, &mut next);
    }
    let shared = prev[b];
    (b as u32 - shared, a as u32 - shared)
}

fn patch_counts(diff: &str) -> (u32, u32) {
    // Codex also supplies bare + / - lines for simple added or removed files.
    let has_hunks = lines(diff).any(|line| line.starts_with("@@"));
    let mut inside = !has_hunks;
    let (mut added, mut removed) = (0, 0);
    for line in lines(diff) {
        if line.starts_with("@@") {
            inside = true;
        }
        if line.starts_with("diff ") {
            inside = !has_hunks;
        }
        if !inside {
            continue;
        }
        if line.starts_with('+') && !line.starts_with("+++ ") {
            added += 1;
        }
        if line.starts_with('-') && !line.starts_with("--- ") {
            removed += 1;
        }
    }
    (added, removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_diff_keeps_shared_lines_and_respects_the_cost_cap() {
        for (a, b, want) in [
            ("", "", (0, 0)),
            ("a", "b", (1, 1)),
            ("", "a\nb\n", (2, 0)),
            ("a\r\n", "a\r\nb\r\n", (1, 0)),
        ] {
            assert_eq!(line_diff(a, b), want);
        }
        assert_eq!(
            line_diff(&"x\n".repeat(3000), &"x\n".repeat(1500)),
            (1500, 3000)
        );
    }
}

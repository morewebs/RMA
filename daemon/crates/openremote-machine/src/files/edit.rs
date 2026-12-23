//! How Edit finds and replaces text.

use serde_json::Value;

use super::near::likeness;
use super::text::{Lf, lines, numbered};
use crate::args::Args;

pub(super) struct Change {
    pub old: String,
    pub new: String,
    pub all: bool,
}

const OLD: &[&str] = &["old_string", "old_str", "oldText", "old_text"];
const NEW: &[&str] = &["new_string", "new_str", "newText", "new_text"];
const ALL: &[&str] = &["replace_all", "replaceAll"];

/// The changes a call asks for, in order.
pub(super) fn wanted(args: &Value) -> Result<Vec<Change>, String> {
    let args = Args::new(args);
    let parsed;
    let list = match args.raw(&["edits"]).map(|(_, value)| value) {
        // Some clients send nested arguments as JSON text.
        Some(Value::String(text)) if text.trim().is_empty() => None,
        Some(Value::String(text)) => {
            parsed = serde_json::from_str::<Value>(text)
                .map_err(|error| format!("`edits` is not a list: {error}."))?;
            Some(&parsed)
        }
        other => other,
    };
    let list = match list {
        None => None,
        Some(Value::Array(list)) if list.is_empty() => None,
        Some(Value::Array(list)) => Some(list),
        Some(_) => return Err("`edits` must be a list of {old_string, new_string}.".into()),
    };
    let Some(list) = list else {
        return Ok(vec![change(&args)?]);
    };
    if args.text(OLD).is_some_and(|old| !old.is_empty()) {
        return Err("Give either `edits` or `old_string` and `new_string`, not both.".into());
    }
    list.iter()
        .enumerate()
        .map(|(at, one)| {
            change(&Args::new(one))
                .map_err(|why| format!("Edit {} of {}: {why}", at + 1, list.len()))
        })
        .collect()
}

fn change(args: &Args) -> Result<Change, String> {
    Ok(Change {
        old: args.need_text(OLD)?,
        new: args.need_text(NEW)?,
        all: args.flag(ALL)?.unwrap_or(false),
    })
}

/// Applies every change in order, or none.
pub(super) fn apply(text: &str, changes: &[Change]) -> Result<String, String> {
    let mut now = text.to_string();
    let mut places: Vec<Option<usize>> = {
        let file = Lf::new(text);
        let place = |change: &Change| {
            let (number, _) = strip_numbers(&change.old.replace("\r\n", "\n"))?;
            line_start(&file.text, number)
        };
        changes.iter().map(place).collect()
    };
    for (at, change) in changes.iter().enumerate() {
        let done = apply_one(&now, change, places[at]).map_err(|why| {
            if changes.len() == 1 {
                why
            } else {
                format!(
                    "Edit {} of {}: {why}\nNone of the edits were made.",
                    at + 1,
                    changes.len()
                )
            }
        })?;
        for place in &mut places[at + 1..] {
            *place = place.and_then(|place| done.moved(place));
        }
        now = done.text;
    }
    Ok(now)
}

/// A text after one change, and what was replaced where.
struct Done {
    text: String,
    hits: Vec<usize>,
    old: String,
    new: String,
}

impl Done {
    /// Where a place in the text before the change is now. `None` when it was
    /// inside what changed.
    fn moved(&self, place: usize) -> Option<usize> {
        let (old, new) = (self.old.as_bytes(), self.new.as_bytes());
        let same = |(a, b): &(&u8, &u8)| a == b;
        // What both have at their start and end did not change.
        let lead = old.iter().zip(new).take_while(same).count();
        let ends = old[lead..].iter().rev().zip(new[lead..].iter().rev());
        let tail = ends.take_while(same).count();
        let passed = self
            .hits
            .iter()
            .take_while(|hit| **hit + old.len() - tail <= place)
            .count();
        let inside = self.hits.get(passed).is_some_and(|hit| hit + lead < place);
        (!inside).then(|| place + passed * new.len() - passed * old.len())
    }
}

/// `place` is where the line is whose number `old_string` begins with, if it
/// begins with one.
fn apply_one(text: &str, change: &Change, place: Option<usize>) -> Result<Done, String> {
    let file = Lf::new(text);
    let mut old = change.old.replace("\r\n", "\n");
    let mut new = change.new.replace("\r\n", "\n");
    if old == new {
        return Err(
            "`old_string` and `new_string` are the same, so there is nothing to change.".into(),
        );
    }
    if old.is_empty() {
        if !file.text.is_empty() {
            return Err("`old_string` is empty. Give the text to replace, or use Write to replace the whole file.".into());
        }
        return Ok(Done {
            text: new.clone(),
            hits: Vec::new(),
            old,
            new,
        });
    }
    let find =
        |old: &str| -> Vec<usize> { file.text.match_indices(old).map(|(at, _)| at).collect() };
    let mut hits = find(&old);
    if hits.is_empty() {
        if let Some((bare_old, bare_new)) = without_numbers(&old, &new) {
            // The number has to fit, or it is not one that Read gave: rows of
            // data can begin with a number and a tab as well. It names one
            // place, so it cannot stand for every one. It may also be out of
            // date, so it does not choose between several either.
            let fits = |at: usize| file.text.as_bytes()[at..].starts_with(bare_old.as_bytes());
            if !change.all && place.is_some_and(fits) {
                hits = find(&bare_old);
            }
            old = bare_old;
            if !hits.is_empty() {
                new = bare_new;
            }
        }
    }
    if hits.is_empty() {
        return Err(not_found(&file.text, &old, &new));
    }
    if hits.len() > 1 && !change.all {
        return Err(not_unique(&file.text, &hits));
    }
    let mut out = String::with_capacity(text.len() + new.len());
    let mut from = 0;
    for &at in &hits {
        let range = at..at + old.len();
        out.push_str(&text[from..file.original(range.start)]);
        from = file.original(range.end);
        match file.line_end(range) {
            "\r\n" => out.push_str(&new.replace('\n', "\r\n")),
            _ => out.push_str(&new),
        }
    }
    out.push_str(&text[from..]);
    if out == text {
        return Err("The file already reads that way, so there is nothing to change.".into());
    }
    Ok(Done {
        text: out,
        hits,
        old,
        new,
    })
}

/// Where a line begins, counted from 1.
fn line_start(text: &str, number: usize) -> Option<usize> {
    match number.checked_sub(2) {
        None => (number == 1).then_some(0),
        Some(before) => text.match_indices('\n').nth(before).map(|(at, _)| at + 1),
    }
}

/// The same change without line numbers copied from Read. Only when every old
/// line has one and they count up, so real text is not taken for numbers.
fn without_numbers(old: &str, new: &str) -> Option<(String, String)> {
    let (_, old) = strip_numbers(old)?;
    // New text may be written with or without them, but not half and half.
    let rows = |text: &str| {
        text.lines()
            .filter(|line| split_number(line).is_some())
            .count()
    };
    let new = match rows(new) {
        0 => new.to_string(),
        n if n == new.lines().count() => new
            .split_inclusive('\n')
            .filter_map(|line| split_number(line).map(|(_, rest)| rest))
            .collect(),
        _ => return None,
    };
    Some((old, new))
}

/// A text without its line numbers, and the first of them.
fn strip_numbers(text: &str) -> Option<(usize, String)> {
    let mut out = String::with_capacity(text.len());
    let first = split_number(text)?.0;
    let mut before = None;
    for line in text.split_inclusive('\n') {
        let (number, rest) = split_number(line)?;
        if before.is_some_and(|before: usize| before.checked_add(1) != Some(number)) {
            return None;
        }
        before = Some(number);
        out.push_str(rest);
    }
    (!out.trim().is_empty()).then_some((first, out))
}

fn split_number(line: &str) -> Option<(usize, &str)> {
    let line = line.trim_start_matches(' ');
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    let number = line[..digits].parse().ok()?;
    let rest = &line[digits..];
    let rest = rest
        .strip_prefix('\t')
        .or_else(|| rest.strip_prefix('\u{2192}'))?;
    Some((number, rest))
}

fn not_unique(text: &str, hits: &[usize]) -> String {
    const MOST: usize = 20;
    let mut line = 1;
    let mut from = 0;
    let mut at = Vec::new();
    for hit in hits.iter().take(MOST) {
        line += text[from..*hit].matches('\n').count();
        from = *hit;
        at.push(line.to_string());
    }
    if hits.len() > MOST {
        at.push("more".into());
    }
    format!(
        "`old_string` is in the file {} times, at lines {}. Include more of the lines around the one you mean, or set replace_all to change every one.",
        hits.len(),
        at.join(", ")
    )
}

fn not_found(text: &str, old: &str, new: &str) -> String {
    let mut out = String::from("`old_string` is not in the file, so nothing was changed.");
    if new.trim().len() >= 8 {
        if let Some(at) = text.find(new) {
            let line = text[..at].matches('\n').count() + 1;
            out.push_str(&format!(
                " `new_string` is already there, at line {line}: this edit may have been made before."
            ));
            return out;
        }
    }
    let file = lines(text);
    let wanted = lines(old);
    let Some((start, only_spaces)) = closest(&file, &wanted) else {
        out.push_str(" Nothing in it looks similar. Read the file again to see what it says now.");
        return out;
    };
    // Text that is there, but not at the line number that came with it, does
    // not differ at all.
    out.push_str(if only_spaces && !text.contains(old) {
        " These lines differ from it only in spaces, tabs or blank ends:\n"
    } else {
        " The closest lines are:\n"
    });
    let from = start.saturating_sub(2);
    let to = (start + wanted.len().min(30) + 2).min(file.len());
    for (at, line) in file.iter().enumerate().take(to).skip(from) {
        out.push_str(&numbered(at + 1, line));
    }
    out.push_str("Copy the text exactly from the file, without the line numbers.");
    out
}

/// Where the file is most like `wanted`, and whether spacing is all that
/// differs.
fn closest(file: &[&str], wanted: &[&str]) -> Option<(usize, bool)> {
    const MOST_WANTED: usize = 60;
    const MOST_LINES: usize = 100_000;
    let bare = |line: &str| line.split_whitespace().collect::<Vec<_>>().join(" ");
    let lead = wanted
        .iter()
        .take_while(|line| line.trim().is_empty())
        .count();
    let wanted: Vec<String> = wanted[lead..]
        .iter()
        .take(MOST_WANTED)
        .map(|line| bare(line))
        .collect();
    let file: Vec<String> = file
        .iter()
        .take(MOST_LINES)
        .map(|line| bare(line))
        .collect();
    let first = wanted.iter().find(|line| !line.is_empty())?;

    let mut best = (0, 0);
    for start in 0..file.len() {
        let same = wanted
            .iter()
            .zip(&file[start..])
            .filter(|(a, b)| !a.is_empty() && a == b)
            // A lone bracket says little about where this is.
            .map(|(a, _)| if a.len() > 3 { 4 } else { 1 })
            .sum::<usize>();
        if same > best.0 {
            best = (same, start);
        }
    }
    if best.0 >= 4 {
        let found = &file[best.1..(best.1 + wanted.len()).min(file.len())];
        return Some((best.1.saturating_sub(lead), found == wanted.as_slice()));
    }
    let (score, at) = file
        .iter()
        .enumerate()
        .take(10_000)
        .filter(|(_, line)| !line.is_empty() && line.len() < 200)
        .map(|(at, line)| {
            let inside = first.len() >= 8 && line.contains(first.as_str());
            (if inside { 1.0 } else { likeness(line, first) }, at)
        })
        .fold(
            (0.0, 0),
            |best, now| if now.0 > best.0 { now } else { best },
        );
    (score >= 0.5).then_some((at, false))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn one(text: &str, old: &str, new: &str) -> Result<String, String> {
        apply(
            text,
            &[Change {
                old: old.into(),
                new: new.into(),
                all: false,
            }],
        )
    }

    #[test]
    fn line_ends_of_the_file_win() {
        assert_eq!(
            one("a\r\nb\r\nc\r\n", "a\nb", "x\ny\nz").unwrap(),
            "x\r\ny\r\nz\r\nc\r\n"
        );
        assert_eq!(one("a\nb\n", "a\r\nb", "x\r\ny").unwrap(), "x\ny\n");
        // Untouched lines of a mixed file keep the end they had.
        assert_eq!(one("a\r\nb\nc\r\n", "b\n", "B\n").unwrap(), "a\r\nB\nc\r\n");
        assert_eq!(
            one("a\r\nb\r\n", "a", "a\nnew").unwrap(),
            "a\r\nnew\r\nb\r\n"
        );
    }

    #[test]
    fn copied_line_numbers_are_dropped() {
        let text = "fn a() {\n    1\n}\n";
        let fixed = one(
            text,
            "     1\tfn a() {\n     2\t    1\n",
            "     1\tfn a() {\n     2\t    2\n",
        );
        assert_eq!(fixed.unwrap(), "fn a() {\n    2\n}\n");
        assert_eq!(
            one(text, "2\u{2192}    1", "    7").unwrap(),
            "fn a() {\n    7\n}\n"
        );
        // Numbers that do not count up are the file's own business.
        assert!(one(text, "1\tfn a() {\n9\t    1\n", "x").is_err());
    }

    #[test]
    fn a_line_number_has_to_fit_the_line() {
        // Row 42 is gone. The number is data, and row 41 is not what was meant.
        let rows = "41\tactive\n43\tidle\n";
        let error = one(rows, "42\tactive", "42\tclosed").unwrap_err();
        assert!(error.contains("     1\t41\tactive"), "{error}");
        let all = |old: &str| Change {
            old: old.into(),
            new: "x".into(),
            all: true,
        };
        assert!(apply(rows, &[all("42\tactive")]).is_err());
        assert!(apply("a\nb\n", &[all("1\ta")]).is_err());

        // It may be out of date, so it does not choose between several.
        let several = one("go()\nx\ngo()\n", "3\tgo()", "stop()").unwrap_err();
        assert!(several.contains("2 times, at lines 1, 3."), "{several}");
        assert_eq!(one("a\r\nb\r\n", "2\tb", "2\tc").unwrap(), "a\r\nc\r\n");
        // Not at the start of the line, past the end, and no line at all.
        for old in [
            "1\to()",
            "9\tgo()",
            "0\tgo()",
            "18446744073709551615\tgo()\n0\tx",
        ] {
            assert!(one("go()\nx\n", old, "y").is_err(), "{old}");
        }
        let moved = one("new\ngo()\n", "1\tgo()", "stop()").unwrap_err();
        assert!(
            moved.contains("closest lines") && moved.contains("     2\tgo()"),
            "{moved}"
        );
    }

    fn list(text: &str, edits: &[(&str, &str)]) -> Result<String, String> {
        let change = |(old, new): &(&str, &str)| Change {
            old: (*old).into(),
            new: (*new).into(),
            all: false,
        };
        apply(text, &edits.iter().map(change).collect::<Vec<_>>())
    }

    #[test]
    fn line_numbers_in_a_list_are_those_of_the_file_before_it() {
        // Line 3 is another line by the time the second edit is made.
        let error = list(
            "a\ngo()\ngo()\n",
            &[("1\ta", "a\nb"), ("3\tgo()", "stop()")],
        );
        let error = error.unwrap_err();
        assert!(
            error.starts_with("Edit 2 of 2: `old_string` is in the file 2 times"),
            "{error}"
        );
        for (text, first, second, wanted) in [
            // Lines added above, below and in front, and lines taken away.
            (
                "a\nb\ngo()\n",
                ("1\ta", "a\nnew"),
                ("3\tgo()", "stop()"),
                "a\nnew\nb\nstop()\n",
            ),
            (
                "a\nb\ngo()\n",
                ("3\tgo()", "go()\nnew"),
                ("1\ta", "A"),
                "A\nb\ngo()\nnew\n",
            ),
            ("a\nb\n", ("a", "new\na"), ("1\ta", "A"), "new\nA\nb\n"),
            (
                "a\nb\ngo()\n",
                ("a\nb\n", ""),
                ("3\tgo()", "stop()"),
                "stop()\n",
            ),
            (
                "a\r\nb\r\ngo()\r\n",
                ("a", "a\nnew"),
                ("3\tgo()", "stop()"),
                "a\r\nnew\r\nb\r\nstop()\r\n",
            ),
            (
                "\u{e9}\n\u{fc}\ngo()\n",
                ("\u{e9}", "\u{e8}\u{20ac}\n"),
                ("2\t\u{fc}", "u"),
                "\u{e8}\u{20ac}\n\nu\ngo()\n",
            ),
        ] {
            assert_eq!(list(text, &[first, second]).unwrap(), wanted, "{text:?}");
        }
        // The line itself is gone, and another one like it is not meant.
        let gone = list("go()\nx go()\n", &[("go()\nx", "x"), ("1\tgo()", "y")]);
        assert!(gone.is_err());

        let every = Change {
            old: "a\n".into(),
            new: String::new(),
            all: true,
        };
        let numbered = Change {
            old: "4\tb".into(),
            new: "c".into(),
            all: false,
        };
        assert_eq!(
            apply("a\nx\na\nb\na\n", &[every, numbered]).unwrap(),
            "x\nc\n"
        );
    }

    #[test]
    fn many_replacements_in_a_large_file_are_quick() {
        // Work that grows with matches times size would take minutes here.
        let text = "a,b,c,d,e,f,g,h,i,j\r\n".repeat(100_000);
        let all = Change {
            old: "c".into(),
            new: "C".into(),
            all: true,
        };
        let done = apply(&text, &[all]).unwrap();
        assert_eq!(done, text.replace('c', "C"));
    }

    #[test]
    fn numbers_that_are_in_the_file_are_matched_as_they_are() {
        assert_eq!(
            one("1\tone\n2\ttwo\n", "1\tone", "1\tuno").unwrap(),
            "1\tuno\n2\ttwo\n"
        );
    }

    #[test]
    fn indentation_is_never_guessed() {
        let error = one(
            "if x:\n        go()\n",
            "if x:\n    go()",
            "if x:\n    stop()",
        )
        .unwrap_err();
        assert!(error.contains("only in spaces"), "{error}");
        assert!(error.contains("     2\t        go()"), "{error}");
    }

    #[test]
    fn a_second_try_is_told_it_was_done() {
        let error = one("let total = 2;\n", "let total = 1;", "let total = 2;").unwrap_err();
        assert!(error.contains("already there, at line 1"), "{error}");
    }

    #[test]
    fn repeats_are_counted_with_their_lines() {
        let error = one("x\ny\nx\n\nx x\n", "x", "z").unwrap_err();
        assert!(error.contains("4 times, at lines 1, 3, 5, 5."), "{error}");
        let all = Change {
            old: "x".into(),
            new: "z".into(),
            all: true,
        };
        assert_eq!(apply("x\ny\nx\n", &[all]).unwrap(), "z\ny\nz\n");
    }

    #[test]
    fn edits_come_as_a_list_or_as_json_text() {
        let list = json!([{ "old_string": "a", "new_string": "b" }, { "old_string": "b", "new_string": "c", "replace_all": "true" }]);
        for args in [
            json!({ "edits": list, "old_string": "", "new_string": "" }),
            json!({ "edits": list.to_string() }),
        ] {
            assert_eq!(apply("a", &wanted(&args).unwrap()).unwrap(), "c");
        }
        assert!(wanted(&json!({ "edits": list, "old_string": "x", "new_string": "y" })).is_err());
        assert!(
            wanted(&json!({ "edits": [{ "old_string": "a" }] }))
                .err()
                .unwrap()
                .contains("Edit 1 of 1")
        );
        assert!(wanted(&json!({ "edits": 5 })).is_err());
    }
}

//! What an agent is handed of another chat it reads: whole messages, the
//! newest first in pages, each tool call as a short line. A page says which
//! messages it holds and how to get the ones before it.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use openremote_core::{Event, EventPayload, MessageRole, Session};
use serde_json::Value;

use super::composer::{READ_LIMIT, TranscriptPart, chat_line, parts_by};

/// The most of a chat a read gives, in bytes, when it asks for no number of
/// messages and the reader is a lead looking at a worker.
const SHORT_LIMIT: usize = 8_000;
/// Such a read gives the newest message, and the ones before it only while
/// all of them fit in this: a last message can be one closing line.
const LATEST_ROOM: usize = 2_000;
/// After one message, this many different tool calls are listed. The ones
/// before them are counted by tool.
const CALLS_LISTED: usize = 10;
const TOOLS_COUNTED: usize = 8;
/// The longest detail a tool line carries, in characters.
const DETAIL: usize = 80;

/// Which messages a read is for. Messages are numbered from 1, the oldest.
#[derive(Clone, Copy, Debug, Default)]
pub struct ReadPage {
    /// This many messages.
    pub tail: Option<usize>,
    /// The ones before this number.
    pub before: Option<usize>,
}

/// One page of a chat. A `short` read that names no number of messages gets
/// little more than the newest one.
pub(super) fn page(chat: &Session, events: &[Event], ask: ReadPage, short: bool) -> String {
    let failed = failed_calls(events);
    let workspace = chat.workspace.as_deref();
    let parts = parts_by(events, |name, input, call| {
        tool_line(
            name,
            input,
            workspace,
            call.is_some_and(|id| failed.contains(id)),
        )
    });
    format!("{}\n{}", chat_line(chat), page_of(&parts, ask, short))
}

fn page_of(parts: &[TranscriptPart], ask: ReadPage, short: bool) -> String {
    let count = parts.len();
    if count == 0 {
        return "[No messages yet.]".into();
    }
    let end = ask
        .before
        .map_or(count, |before| before.saturating_sub(1).min(count));
    if end == 0 {
        return format!("[No messages before that one. The chat has {count}.]");
    }
    let tail = ask.tail.filter(|tail| *tail > 0);
    let short = short && ask.tail.is_none();
    let limit = if short { SHORT_LIMIT } else { READ_LIMIT };
    let room = if short && ask.before.is_none() {
        LATEST_ROOM
    } else {
        limit
    };
    let whole: Vec<String> = parts[..end].iter().map(render).collect();
    let mut from = end - 1;
    let mut size = whole[from].len();
    while from > 0
        && tail.is_none_or(|tail| end - from < tail)
        && size + whole[from - 1].len() <= room
    {
        from -= 1;
        size += whole[from].len();
    }
    let mut out = String::new();
    if from > 0 || end < count {
        let which = if from + 1 == end {
            format!("Message {end} of {count}.")
        } else {
            format!("Messages {}-{end} of {count}.", from + 1)
        };
        let earlier = if from > 0 {
            format!(" For earlier ones, read again with before:{}.", from + 1)
        } else {
            String::new()
        };
        out.push_str(&format!("[{which}{earlier}]\n"));
    }
    if size <= limit {
        out.push_str(&whole[from..].concat());
        return out;
    }
    // One message longer than the page: its end is where a conclusion is.
    let text = &whole[from];
    let mut cut = text.len() - limit;
    while !text.is_char_boundary(cut) {
        cut += 1;
    }
    let rest = if short {
        let at = if end < count {
            format!("before:{}, tail:1", end + 1)
        } else {
            "tail:1".to_string()
        };
        format!("read it with {at}")
    } else {
        "it is too long for one read".to_string()
    };
    out.push_str(&format!(
        "\n{}: [start of this message cut; {rest}] {}",
        parts[from].label,
        &text[cut..]
    ));
    out
}

fn render(part: &TranscriptPart) -> String {
    let mut out = match part.role {
        Some(_) => format!("\n{}: {}\n", part.label, part.text),
        None => String::new(),
    };
    let calls = counted(part.tools.iter().map(String::as_str));
    let listed = calls.len().saturating_sub(CALLS_LISTED);
    let (earlier, last) = calls.split_at(listed);
    if !earlier.is_empty() {
        let mut tools: Vec<(&str, usize)> = Vec::new();
        for (line, n) in earlier {
            let name = line.split(' ').next().unwrap_or(line);
            match tools.iter_mut().find(|(tool, _)| *tool == name) {
                Some((_, sum)) => *sum += n,
                None => tools.push((name, *n)),
            }
        }
        let more: usize = tools.iter().skip(TOOLS_COUNTED).map(|(_, n)| n).sum();
        let mut named: Vec<String> = tools
            .iter()
            .take(TOOLS_COUNTED)
            .map(|(name, n)| format!("{name} x{n}"))
            .collect();
        if more > 0 {
            named.push(format!("{more} more"));
        }
        out.push_str(&format!("[earlier tools: {}]\n", named.join(", ")));
    }
    for (line, n) in last {
        let times = if *n > 1 {
            format!(" x{n}")
        } else {
            String::new()
        };
        out.push_str(&format!("[tool: {line}{times}]\n"));
    }
    out
}

/// The lines with how often each came, in the order they first did.
fn counted<'a>(lines: impl Iterator<Item = &'a str>) -> Vec<(&'a str, usize)> {
    let mut at: HashMap<&str, usize> = HashMap::new();
    let mut out: Vec<(&str, usize)> = Vec::new();
    for line in lines {
        match at.get(line) {
            Some(i) => out[*i].1 += 1,
            None => {
                at.insert(line, out.len());
                out.push((line, 1));
            }
        }
    }
    out
}

/// The number of the last thing the chat's agent said (in `turn`, when one is
/// named), as a page numbers it, with its words.
pub(super) fn last_reply(events: &[Event], turn: Option<u64>) -> Option<(usize, String)> {
    let mut number = 0;
    let mut found = None;
    for event in events {
        match &event.payload {
            EventPayload::MessageAdded { message } => {
                number += 1;
                if message.role == MessageRole::Assistant
                    && turn.is_none_or(|turn| message.turn == turn)
                    && !message.text.trim().is_empty()
                {
                    found = Some((number, &message.text));
                }
            }
            // Calls before any message are a part of their own.
            EventPayload::ToolStarted { .. } if number == 0 => number = 1,
            _ => {}
        }
    }
    found.map(|(number, text)| (number, text.clone()))
}

/// The files a chat's agent changed with its App's own editing tools, each
/// once. What its commands changed is not known.
pub(super) fn edited_files(chat: &Session, events: &[Event]) -> Vec<String> {
    let mut files: Vec<String> = Vec::new();
    for event in events {
        let EventPayload::ToolStarted { name, input, .. } = &event.payload else {
            continue;
        };
        if name != "fileChange" && crate::chat_hook::kind_of(name) != "edit" {
            continue;
        }
        for path in paths_in(input) {
            let path = short_path(path, chat.workspace.as_deref());
            if !files.contains(&path) {
                files.push(path);
            }
        }
    }
    files
}

/// What the agent did in some of a chat's messages (numbered from 0, as
/// `parts_by` splits them): the files it edited, and the commands that failed
/// there and did not work later either.
pub(crate) fn work_in(
    chat: &Session,
    events: &[Event],
    messages: std::ops::Range<usize>,
) -> (Vec<String>, Vec<String>) {
    let workspace = chat.workspace.as_deref();
    let failures = failed_calls(events);
    let (mut from, mut to) = (events.len(), events.len());
    let mut count = 0;
    let mut commands: Vec<(usize, String, bool)> = Vec::new();
    for (at, event) in events.iter().enumerate() {
        let command = match &event.payload {
            EventPayload::MessageAdded { .. } => None,
            EventPayload::ToolStarted {
                name,
                input,
                call_id,
                ..
            } => Some((name, input, call_id)),
            _ => continue,
        };
        // Calls before any message are a part of their own.
        if command.is_none() || count == 0 {
            if count == messages.start {
                from = at;
            }
            if count == messages.end {
                to = at;
            }
            count += 1;
        }
        let ran = command
            .filter(|(_, input, _)| input.get("command").is_some() || input.get("cmd").is_some());
        if let Some((name, input, id)) = ran {
            let failed = id.as_deref().is_some_and(|id| failures.contains(id));
            commands.push((at, tool_line(name, input, workspace, false), failed));
        }
    }
    let there = from..to.max(from);
    let mut last: HashMap<&str, bool> = HashMap::new();
    for (_, line, failed) in &commands {
        last.insert(line, *failed);
    }
    let mut failed: Vec<String> = Vec::new();
    for (at, line, bad) in &commands {
        if *bad && there.contains(at) && last[line.as_str()] && !failed.contains(line) {
            failed.push(line.clone());
        }
    }
    (edited_files(chat, &events[there]), failed)
}

fn failed_calls(events: &[Event]) -> HashSet<&str> {
    events
        .iter()
        .filter_map(|event| match &event.payload {
            EventPayload::ToolResult {
                is_error: true,
                call_id: Some(id),
                ..
            } => Some(id.as_str()),
            _ => None,
        })
        .collect()
}

fn text<'a>(input: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter()
        .find_map(|key| input.get(key).and_then(Value::as_str))
        .map(str::trim)
        .filter(|found| !found.is_empty())
}

fn paths_in(input: &Value) -> Vec<&str> {
    let one = text(
        input,
        &[
            "file_path",
            "path",
            "filePath",
            "notebook_path",
            "target_file",
        ],
    );
    if let Some(path) = one {
        return vec![path];
    }
    input
        .get("changes")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|change| text(change, &["path"]))
        .collect()
}

/// A tool call in one line: its name and what it was about. A call's
/// arguments can hold secrets, so a command is named by its program and never
/// given whole, and an address by its host.
fn tool_line(name: &str, input: &Value, workspace: Option<&Path>, failed: bool) -> String {
    let mut line = name.to_string();
    if let Some(detail) = detail(input, workspace) {
        line.push(' ');
        line.extend(detail.lines().next().unwrap_or("").chars().take(DETAIL));
    }
    if failed {
        line.push_str(" (failed)");
    }
    line
}

fn detail(input: &Value, workspace: Option<&Path>) -> Option<String> {
    let paths = paths_in(input);
    if !paths.is_empty() {
        let named: Vec<String> = paths
            .iter()
            .take(3)
            .map(|path| short_path(path, workspace))
            .collect();
        let more = match paths.len() - named.len() {
            0 => String::new(),
            n => format!(" and {n} more"),
        };
        return Some(format!("{}{more}", named.join(", ")));
    }
    let command = input.get("command").or_else(|| input.get("cmd"));
    if command.is_some() || input.get("prompt").is_some() {
        // The agent's own few words on what it was doing.
        if let Some(said) = text(input, &["description"]) {
            return Some(said.to_string());
        }
    }
    if let Some(command) = command {
        let words = match command {
            Value::String(line) => line.clone(),
            Value::Array(args) => args
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(" "),
            _ => return None,
        };
        return program(&words, true);
    }
    if let Some(url) = text(input, &["url"]) {
        let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
        let host = rest.split(['/', '?', '#']).next().unwrap_or("");
        let host = host.rsplit('@').next().unwrap_or("");
        return (!host.is_empty()).then(|| host.to_string());
    }
    text(input, &["action"])
        .filter(|action| plain_word(action))
        .map(str::to_string)
}

/// A path as the chat's own folder names it.
fn short_path(path: &str, workspace: Option<&Path>) -> String {
    let path = path.replace('\\', "/");
    let Some(root) = workspace else {
        return path;
    };
    let root = root.to_string_lossy().replace('\\', "/");
    path.strip_prefix(root.trim_end_matches('/'))
        .and_then(|rest| rest.strip_prefix('/'))
        .filter(|rest| !rest.is_empty())
        .map(str::to_string)
        .unwrap_or(path)
}

/// Programs whose next word says what they do and is never a secret.
const WITH_SUBCOMMAND: &[&str] = &[
    "git", "cargo", "npm", "pnpm", "yarn", "bun", "npx", "go", "docker", "kubectl", "gh", "dotnet",
    "make", "pip", "uv",
];
const SHELLS: &[&str] = &["bash", "sh", "zsh", "pwsh", "powershell", "cmd"];

fn plain_word(word: &str) -> bool {
    word.len() <= 24
        && word.starts_with(|c: char| c.is_ascii_lowercase())
        && word
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, ':' | '_' | '-'))
}

/// The program a command line runs, with its subcommand where that is a plain
/// word: `cargo test`. None when that is not plain to see.
fn program(line: &str, unwrap: bool) -> Option<String> {
    let line = line.trim();
    let (first, rest) = first_word(line);
    if unwrap && SHELLS.contains(&base_name(first).as_str()) {
        // A shell handed the command as one argument.
        let mut rest = rest;
        while !rest.is_empty() {
            let (word, after) = first_word(rest);
            if matches!(
                word.to_ascii_lowercase().as_str(),
                "-c" | "-lc" | "-ic" | "-command" | "/c"
            ) {
                let inner = after.trim();
                let inner = inner.strip_prefix(['"', '\'']).unwrap_or(inner);
                return program(inner.strip_suffix(['"', '\'']).unwrap_or(inner), false);
            }
            rest = after;
        }
        return Some(base_name(first));
    }
    let steps = line
        .split(['\n', ';', '|', '&'])
        .map(str::trim)
        .filter(|step| !step.is_empty());
    for step in steps {
        let mut rest = step;
        loop {
            let (word, after) = first_word(rest);
            if word.is_empty() {
                break;
            }
            let name = base_name(word);
            let sets = word.contains('=');
            if sets || matches!(name.as_str(), "sudo" | "env" | "time") {
                // A quoted value can hold spaces, and its words are not ours.
                if word.contains(['"', '\'', '`', '$']) {
                    return None;
                }
                rest = after;
                continue;
            }
            if matches!(
                name.as_str(),
                "cd" | "export" | "set" | "source" | "." | "pushd"
            ) {
                if step.contains(['"', '\'', '`', '$']) {
                    return None;
                }
                break;
            }
            let known = !name.is_empty()
                && name.len() <= 40
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '+'));
            if !known {
                return None;
            }
            let mut said = name.clone();
            if WITH_SUBCOMMAND.contains(&name.as_str()) {
                let (sub, after) = first_word(after);
                if plain_word(sub) {
                    said = format!("{said} {sub}");
                    let (script, _) = first_word(after);
                    if sub == "run" && name != "docker" && plain_word(script) {
                        said = format!("{said} {script}");
                    }
                }
            }
            return Some(said);
        }
    }
    None
}

/// The first word of a command line, without the quotes around it, and what
/// follows it.
fn first_word(line: &str) -> (&str, &str) {
    let line = line.trim_start();
    if let Some(quote) = line.chars().next().filter(|c| matches!(c, '"' | '\'')) {
        if let Some((word, rest)) = line[1..].split_once(quote) {
            return (word, rest);
        }
    }
    line.split_once(char::is_whitespace).unwrap_or((line, ""))
}

fn base_name(word: &str) -> String {
    let name = word.rsplit(['/', '\\']).next().unwrap_or(word);
    name.strip_suffix(".exe").unwrap_or(name).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn said(role: MessageRole, text: &str) -> TranscriptPart {
        TranscriptPart {
            role: Some(role),
            label: format!("{role:?}"),
            text: text.into(),
            tools: Vec::new(),
        }
    }

    fn chat_of(count: usize, size: usize) -> Vec<TranscriptPart> {
        (1..=count)
            .map(|n| {
                said(
                    MessageRole::Assistant,
                    &format!("<{n}> {}", "x".repeat(size)),
                )
            })
            .collect()
    }

    fn ask(tail: Option<usize>, before: Option<usize>) -> ReadPage {
        ReadPage { tail, before }
    }

    #[test]
    fn the_work_of_some_messages_is_their_edits_and_what_never_worked() {
        let mut chat = super::super::tests::session(openremote_core::SessionStatus::Idle);
        chat.workspace = Some("/work/app".into());
        let id = chat.id;
        let mut events: Vec<Event> = Vec::new();
        let mut add = |payload: Value| {
            let mut event = payload;
            event["seq"] = json!(events.len() + 1);
            event["session_id"] = json!(id);
            events.push(serde_json::from_value(event).expect("an event"));
        };
        let said = |text: &str| json!({"type": "message.added", "message": {"id": text, "role": "assistant", "text": text, "turn": 1}});
        let call = |n: &str, name: &str, input: Value| json!({"type": "tool.started", "turn": 1, "name": name, "input": input, "call_id": n});
        let result = |n: &str, bad: bool| json!({"type": "tool.result", "turn": 1, "name": "Bash", "output": "", "is_error": bad, "call_id": n});
        add(said("zero"));
        add(call(
            "0",
            "Edit",
            json!({"file_path": "/work/app/before.rs"}),
        ));
        add(said("one"));
        add(call(
            "1",
            "Edit",
            json!({"file_path": "/work/app/src/a.rs"}),
        ));
        add(call(
            "2",
            "Bash",
            json!({"command": "cargo test --token abc"}),
        ));
        add(result("2", true));
        add(call("3", "Bash", json!({"command": "npm test"})));
        add(result("3", true));
        add(said("two"));
        add(call("4", "Bash", json!({"command": "npm test"})));
        add(result("4", false));
        add(call(
            "5",
            "Edit",
            json!({"file_path": "/work/app/after.rs"}),
        ));

        let (files, failed) = work_in(&chat, &events, 1..2);
        assert_eq!(files, ["src/a.rs"]);
        assert_eq!(failed, ["Bash cargo test"]);
        let (files, failed) = work_in(&chat, &events, 2..3);
        assert_eq!((files, failed.len()), (vec!["after.rs".to_string()], 0));
        assert_eq!(work_in(&chat, &events, 3..3), (vec![], vec![]));
    }

    #[test]
    fn a_short_read_gives_the_newest_message_and_the_way_to_the_rest() {
        let parts = chat_of(12, 3_000);
        let newest = page_of(&parts, ask(None, None), true);
        assert!(
            newest.starts_with("[Message 12 of 12. For earlier ones, read again with before:12.]"),
            "{newest}"
        );
        assert!(newest.contains("<12>") && !newest.contains("<11>"));
        // The page it names holds whole messages, and names the next.
        let earlier = page_of(&parts, ask(None, Some(12)), true);
        assert!(earlier.starts_with("[Messages 10-11 of 12."), "{earlier}");
        assert!(earlier.contains("before:10"), "{earlier}");
        assert!(!earlier.contains("<12>") && !earlier.contains("<9>"));
        assert!(earlier.len() < SHORT_LIMIT + 200);
    }

    #[test]
    fn every_message_is_reached_page_by_page() {
        let parts = chat_of(30, 1_500);
        for short in [true, false] {
            let (mut before, mut seen) = (None, Vec::new());
            for _ in 0..40 {
                let page = page_of(&parts, ask(None, before), short);
                let here: Vec<usize> = (1..=30)
                    .filter(|n| page.contains(&format!("<{n}>")))
                    .collect();
                seen.extend(here.iter().rev().copied());
                before = page
                    .split_once("before:")
                    .and_then(|(_, rest)| rest.split_once('.'))
                    .and_then(|(n, _)| n.parse().ok());
                if before.is_none() {
                    break;
                }
            }
            assert_eq!(seen, (1..=30).rev().collect::<Vec<_>>());
        }
    }

    #[test]
    fn a_short_last_message_comes_with_what_was_said_before_it() {
        let mut parts = chat_of(3, 500);
        parts.push(said(MessageRole::Assistant, "Done."));
        let page = page_of(&parts, ask(None, None), true);
        assert!(page.contains("Done.") && page.contains("<3>"), "{page}");
        // A number asked for is the number given.
        let one = page_of(&parts, ask(Some(1), None), true);
        assert!(one.contains("Done.") && !one.contains("<3>"), "{one}");
    }

    #[test]
    fn a_message_longer_than_a_page_keeps_its_end_and_is_whole_when_asked_for() {
        let long = format!("OPENING {} CONCLUSION", "x".repeat(20_000));
        let parts = vec![said(MessageRole::Assistant, &long)];
        let page = page_of(&parts, ask(None, None), true);
        assert!(page.len() < SHORT_LIMIT + 200);
        assert!(page.contains("CONCLUSION") && page.contains("tail:1"));
        assert!(!page.contains("OPENING"));
        let whole = page_of(&parts, ask(Some(1), None), true);
        assert!(whole.contains("OPENING") && whole.contains("CONCLUSION"));
        // The read-a-chat tool gives as much as it did.
        let full = page_of(&parts, ask(None, None), false);
        assert!(full.contains("OPENING"));
        // Cut on a character, not inside one.
        let wide = vec![said(MessageRole::Assistant, &"\u{e9}".repeat(9_000))];
        page_of(&wide, ask(None, None), true);
    }

    #[test]
    fn an_empty_chat_and_a_number_below_the_first_say_so() {
        assert_eq!(page_of(&[], ask(None, None), true), "[No messages yet.]");
        let parts = chat_of(2, 10);
        for before in [0, 1] {
            let page = page_of(&parts, ask(None, Some(before)), true);
            assert!(page.contains("The chat has 2"), "{page}");
        }
        assert!(page_of(&parts, ask(None, Some(99)), true).contains("<2>"));
    }

    #[test]
    fn repeated_calls_are_one_line_and_a_long_run_is_counted() {
        let mut part = said(MessageRole::Assistant, "working");
        part.tools = vec!["Edit a.rs".into(), "Edit a.rs".into(), "Bash".into()];
        assert!(render(&part).ends_with("[tool: Edit a.rs x2]\n[tool: Bash]\n"));
        part.tools = (0..25).map(|n| format!("Read f{n}.rs")).collect();
        let long = render(&part);
        assert!(long.contains("[earlier tools: Read x15]"), "{long}");
        assert!(!long.contains("f14.rs") && long.contains("f15.rs"));
    }

    #[test]
    fn a_tool_line_says_what_the_call_was_about() {
        let folder = Path::new("/work/app");
        let line = |name: &str, input: Value| tool_line(name, &input, Some(folder), false);
        assert_eq!(
            line(
                "Edit",
                json!({"file_path": "/work/app/src/a.rs", "old_string": "x"})
            ),
            "Edit src/a.rs"
        );
        assert_eq!(
            line("Read", json!({"file_path": "/work/apple/b.rs"})),
            "Read /work/apple/b.rs"
        );
        assert_eq!(
            line(
                "fileChange",
                json!({"changes": [{"path": "a"}, {"path": "b"}, {"path": "c"}, {"path": "d"}]})
            ),
            "fileChange a, b, c and 1 more"
        );
        assert_eq!(
            line(
                "Bash",
                json!({"command": "cargo test -p x", "description": "Run the tests"})
            ),
            "Bash Run the tests"
        );
        assert_eq!(
            line(
                "WebFetch",
                json!({"url": "https://user:pw@example.com/a?token=1"})
            ),
            "WebFetch example.com"
        );
        assert_eq!(line("Other", json!({"text": "private"})), "Other");
        assert_eq!(
            tool_line("Bash", &json!({"command": "make"}), None, true),
            "Bash make (failed)"
        );
    }

    #[test]
    fn a_command_is_named_by_its_program_and_never_by_its_arguments() {
        for (command, said) in [
            ("cargo test --locked", Some("cargo test")),
            ("cd /x && npm run build:web", Some("npm run build:web")),
            ("TOKEN=abc curl -H secret https://x", Some("curl")),
            ("TOKEN=\"a secret b\" curl x", None),
            ("export KEY='a; secret b'", None),
            ("git -C /private status", Some("git")),
            ("docker run secret", Some("docker run")),
            ("mysql -phunter2", Some("mysql")),
            ("echo hunter2", Some("echo")),
            ("/usr/bin/python3 x.py", Some("python3")),
            ("bash -lc 'cd a && cargo fmt'", Some("cargo fmt")),
            (
                "\"C:\\Program Files\\PowerShell\\pwsh.exe\" -NoProfile -Command 'git status'",
                Some("git status"),
            ),
            ("", None),
        ] {
            assert_eq!(program(command, true).as_deref(), said, "{command}");
        }
    }
}

//! The parts RMA adds to a message, and the order they go in.

use serde_json::Value;

/// The marks around RMA's own text. Whatever writes a block takes its mark from
/// here, so `own_words` knows every one.
pub mod tags {
    pub const BOT_BRIEF: &str = "rma-bot-brief";
    pub const OWNER_ANSWERS: &str = "rma-owner-answers";
    /// Written by `openremote_bots::format_memory_context_envelope`.
    pub const PERSONAL_MEMORY: &str = "openremote-personal-memory";
    pub const EARLIER_CHAT: &str = "earlier-chat";
    pub const BROWSER: &str = "openremote-browser";
    pub const PLUGIN: &str = "rma-plugin-context";
}

/// All that a chat is told of adding servers: the command that tells the rest.
/// It has to stay under 15 tokens with the blank line before it, which
/// `scripts/hint-tokens.py` counts in CI.
pub const SERVER_SETUP: &str = "<servers>rma-cli server add --help</servers>";

/// The line over a carried history begins with one of these.
pub(super) const MOVED: &str = "OpenRemote moved this chat from ";
pub(super) const CONTINUES: &str = "This chat is continuing in ";
/// The line over another agent's message.
pub(super) const FROM_AGENT: &str = "[Message from agent \"";
pub(super) const NOT_THE_USER: &str = "\", not from the user]";

const AHEAD: [&str; 4] = [
    tags::BOT_BRIEF,
    tags::PERSONAL_MEMORY,
    tags::OWNER_ANSWERS,
    tags::EARLIER_CHAT,
];
const BEHIND: [&str; 2] = [tags::BROWSER, tags::PLUGIN];

/// One thing RMA adds to what a chat's agent reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Who the bot is, its rules and its memory.
    BotBrief,
    /// The owner's answers to questions of the bot's whose chats are gone.
    BotAnswers,
    /// The chat so far, for a conversation that starts over.
    CarriedHistory,
    /// Which agent the message is from, when it is not the user's.
    OriginLine,
    /// The browser's open tabs, or what changed in them.
    BrowserTabs,
    /// How the chat can add a server, while the user lets chats do that.
    ServerSetup,
    /// A plugin's words as the conversation begins.
    PluginOpening(String),
    /// A plugin's words beside one message or one tool result.
    PluginContext(String),
}

impl Kind {
    /// The part's name, and the plugin it is from.
    pub fn name(&self) -> (&'static str, Option<&str>) {
        match self {
            Kind::BotBrief => ("bot_brief", None),
            Kind::BotAnswers => ("bot_answers", None),
            Kind::CarriedHistory => ("carried_history", None),
            Kind::OriginLine => ("origin_line", None),
            Kind::BrowserTabs => ("browser_tabs", None),
            Kind::ServerSetup => ("server_setup", None),
            Kind::PluginOpening(plugin) => ("plugin_opening", Some(plugin)),
            Kind::PluginContext(plugin) => ("plugin_context", Some(plugin)),
        }
    }

    /// The part's key in a chat's record.
    pub(super) fn key(&self) -> String {
        match self.name() {
            (name, Some(plugin)) => format!("{name}:{plugin}"),
            (name, None) => name.to_string(),
        }
    }

    /// Its place in the message; the user's words come after the origin line.
    fn place(&self) -> u8 {
        match self {
            Kind::BotBrief => 0,
            Kind::BotAnswers => 1,
            Kind::CarriedHistory => 2,
            Kind::OriginLine => 3,
            Kind::BrowserTabs => 4,
            Kind::ServerSetup => 5,
            Kind::PluginOpening(_) | Kind::PluginContext(_) => 6,
        }
    }
}

/// What to remember of a part once the agent has it.
#[derive(Clone, Debug)]
pub struct Due {
    /// How often the conversation had been compacted when it was written.
    pub(super) compactions: u64,
    /// How often it had started over.
    pub(super) starts: u64,
    /// What it told, as its writer compares it next time.
    pub(super) mark: Value,
}

/// A part ready to go: its text (empty when its writer had nothing to say)
/// and, for one that is told once, what to remember of it.
#[derive(Clone, Debug)]
pub struct Part {
    pub kind: Kind,
    pub text: String,
    pub(super) due: Option<Due>,
}

impl Part {
    /// A part that belongs to this message alone.
    pub fn once(kind: Kind, text: String) -> Self {
        Self {
            kind,
            text,
            due: None,
        }
    }

    /// A part the conversation keeps, so it is told once.
    pub fn kept(kind: Kind, text: String, due: Due) -> Self {
        Self {
            kind,
            text,
            due: Some(due),
        }
    }
}

/// The message as the App receives it. The origin line sits directly on the
/// words it is about, so nothing else is taken for that agent's.
pub(super) fn assemble(words: &str, parts: &[Part]) -> String {
    let mut ordered: Vec<&Part> = parts.iter().filter(|p| !p.text.is_empty()).collect();
    ordered.sort_by_key(|p| p.kind.place());
    let origin = ordered.iter().find(|p| p.kind == Kind::OriginLine);
    let said = match origin {
        Some(origin) if !words.is_empty() => format!("{}\n{words}", origin.text),
        Some(origin) => origin.text.clone(),
        None => words.to_string(),
    };
    let around = |ahead: bool| {
        ordered
            .iter()
            .filter(move |p| {
                p.kind != Kind::OriginLine && (p.kind.place() < Kind::OriginLine.place()) == ahead
            })
            .map(|p| p.text.as_str())
    };
    let blocks: Vec<&str> = around(true)
        .chain(std::iter::once(said.as_str()).filter(|said| !said.is_empty()))
        .chain(around(false))
        .collect();
    blocks.join("\n\n")
}

/// What follows the marked block `text` begins with, or None when it begins
/// with none of them. A block that was cut off has nothing after it.
fn after_block<'a>(text: &'a str, tags: &[&str]) -> Option<&'a str> {
    tags.iter().find_map(|tag| {
        let inner = text.strip_prefix('<')?.strip_prefix(tag)?;
        if !inner.starts_with(['>', ' ']) {
            return None;
        }
        let closing = format!("</{tag}>");
        Some(
            inner
                .find(&closing)
                .map_or("", |at| &inner[at + closing.len()..]),
        )
    })
}

/// What follows the hint on adding servers. It is known by all of it, not by
/// its mark, which people may well write themselves.
fn after_hint(text: &str) -> Option<&str> {
    let rest = text.strip_prefix(SERVER_SETUP)?;
    (rest.is_empty() || rest.starts_with(['\n', '\r'])).then_some(rest)
}

/// `assemble` undone: the words of a message as an App keeps it in its own
/// history, without anything RMA put around them. Empty when RMA's text was
/// all of it. Whatever reads an App's history shows this and never the rest.
pub fn own_words(text: &str) -> &str {
    let mut words = text.trim();
    loop {
        // The line over the history goes with it.
        let block = match words.strip_prefix(MOVED).or(words.strip_prefix(CONTINUES)) {
            Some(line) => line
                .split_once('\n')
                .map(|(_, below)| below)
                .filter(|below| after_block(below, &[tags::EARLIER_CHAT]).is_some()),
            None => Some(words),
        };
        match block.and_then(|block| after_block(block, &AHEAD)) {
            Some(rest) => words = rest.trim_start(),
            None => break,
        }
    }
    let (line, said) = words.split_once('\n').unwrap_or((words, ""));
    if line.starts_with(FROM_AGENT) && line.trim_end().ends_with(NOT_THE_USER) {
        words = said;
    }
    // Behind the words there is nothing but blocks, from the first one on.
    let only_blocks = |from: usize| {
        let mut rest = words[from..].trim();
        while let Some(after) = after_block(rest, &BEHIND).or_else(|| after_hint(rest)) {
            rest = after.trim_start();
        }
        rest.is_empty()
    };
    let gaps = words.match_indices("\n\n<").map(|(at, _)| at);
    match std::iter::once(0).chain(gaps).find(|&at| only_blocks(at)) {
        Some(at) => words[..at].trim(),
        None => words.trim(),
    }
}

/// The name in the brief a message opens with: what to call a bot's chat in
/// which nobody has said anything.
pub fn briefed_bot(text: &str) -> Option<&str> {
    let text = text.trim_start();
    after_block(text, &[tags::BOT_BRIEF])?;
    let line = text.lines().nth(1)?.strip_prefix("# Bot Brief: ")?;
    let name = line
        .rsplit_once(" (@")
        .map_or(line, |(name, _)| name)
        .trim();
    (!name.is_empty()).then_some(name)
}

/// Text that goes inside a marked block. It cannot close the block and go on
/// outside it, where it would read as RMA's or the user's own words.
pub fn inside(text: &str, tag: &str) -> String {
    let closing = format!("</{}", tag.to_ascii_lowercase());
    // Lowering ASCII keeps every byte in its place.
    let lower = text.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    while let Some(at) = lower[from..].find(&closing) {
        let at = from + at;
        out.push_str(&text[from..at]);
        out.push_str("<\\/");
        from = at + 2;
    }
    out.push_str(&text[from..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(kind: Kind, text: &str) -> Part {
        Part::once(kind, text.into())
    }

    #[test]
    fn the_parts_go_in_one_order_however_they_were_gathered() {
        let parts = [
            part(Kind::PluginContext("p".into()), "PLUGIN"),
            part(Kind::ServerSetup, "SERVERS"),
            part(Kind::BrowserTabs, "TABS"),
            part(Kind::OriginLine, "FROM"),
            part(Kind::CarriedHistory, "EARLIER"),
            part(Kind::BotAnswers, "ANSWERS"),
            part(Kind::BotBrief, "BRIEF"),
        ];
        assert_eq!(
            assemble("words", &parts),
            "BRIEF\n\nANSWERS\n\nEARLIER\n\nFROM\nwords\n\nTABS\n\nSERVERS\n\nPLUGIN"
        );
        assert_eq!(assemble("words", &[]), "words");
        // A message that is only a picture, and a writer with nothing to say.
        let quiet = part(Kind::PluginOpening("p".into()), "");
        assert_eq!(assemble("", &[quiet, parts[2].clone()]), "TABS");
    }

    #[test]
    fn a_persons_words_come_back_out_of_everything_added() {
        let block = |tag: &str, text: &str| format!("<{tag}>\n{text}\n</{tag}>");
        let memory = openremote_bots::format_memory_context_envelope(&["Likes tea"]).unwrap();
        assert!(memory.starts_with(&format!("<{}>", tags::PERSONAL_MEMORY)));
        let brief = format!(
            "{}\n\n{memory}",
            block(
                tags::BOT_BRIEF,
                "# Bot Brief: Scout (@scout)\n\nBe kind.\n\n<b>"
            )
        );
        let parts = [
            part(Kind::BotBrief, &brief),
            part(Kind::BotAnswers, &block(tags::OWNER_ANSWERS, "Yes")),
            part(
                Kind::CarriedHistory,
                &format!(
                    "{CONTINUES}the home folder with a fresh session. Below.\n{}",
                    block(tags::EARLIER_CHAT, "User: hello")
                ),
            ),
            part(
                Kind::BrowserTabs,
                &block(tags::BROWSER, "- a <openremote-browser>\n\n<x>"),
            ),
            part(Kind::ServerSetup, SERVER_SETUP),
            part(
                Kind::PluginContext("p".into()),
                &format!("<{0} plugin=\"P\">\nhi\n</{0}>", tags::PLUGIN),
            ),
        ];
        let words = "Fix the map\n\n<div> it is\n\nbroken";
        for count in 0..=parts.len() {
            assert_eq!(own_words(&assemble(words, &parts[..count])), words);
            assert_eq!(own_words(&assemble(words, &parts[count..])), words);
            assert_eq!(own_words(&assemble("", &parts[..count])), "");
        }
        assert_eq!(briefed_bot(&assemble("Hi", &parts)), Some("Scout"));
        assert_eq!(briefed_bot("# Bot Brief: Scout (@scout)"), None);
    }

    #[test]
    fn only_rmas_own_text_is_taken_out() {
        let from = format!("{FROM_AGENT}Lead{NOT_THE_USER}\nRun the tests");
        assert_eq!(own_words(&from), "Run the tests");
        assert_eq!(own_words("<rma-bot-brief>\ncut off"), "");
        for words in [
            "",
            "Plain",
            "<b>Hello</b>",
            "<rma-bot-briefing>x",
            "This chat is continuing in French",
            "OpenRemote moved this chat from A\nwhy?",
            "What does </openremote-browser> mean?",
        ] {
            assert_eq!(own_words(words), words);
        }
    }

    #[test]
    fn server_hint_is_not_user_history() {
        let hint = part(Kind::ServerSetup, SERVER_SETUP);
        for words in [
            "Add my server",
            "<servers>web, db</servers>",
            "Read this:\n\n<servers>web</servers>",
            "<servers>rma-cli server add --help</servers> is what it said",
            "",
        ] {
            let sent = assemble(words, std::slice::from_ref(&hint));
            assert_eq!(own_words(&sent), words);
            if !words.is_empty() {
                assert_eq!(own_words(words), words);
            }
        }
        // The user's own words about it stay where they are.
        let quoted = format!("What is this?\n\n{SERVER_SETUP} and why?");
        assert_eq!(own_words(&quoted), quoted);
    }

    #[test]
    fn a_block_cannot_be_closed_from_inside() {
        assert_eq!(
            inside(
                "é </earlier-chat> </EARLIER-chat x </other>",
                "earlier-chat"
            ),
            "é <\\/earlier-chat> <\\/EARLIER-chat x </other>"
        );
        assert_eq!(inside("plain", "earlier-chat"), "plain");
    }
}

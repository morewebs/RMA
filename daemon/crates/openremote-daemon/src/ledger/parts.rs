//! The parts RMA adds to a message, and the order they go in.

use serde_json::Value;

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
            Kind::PluginOpening(_) | Kind::PluginContext(_) => 5,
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
            part(Kind::BrowserTabs, "TABS"),
            part(Kind::OriginLine, "FROM"),
            part(Kind::CarriedHistory, "EARLIER"),
            part(Kind::BotAnswers, "ANSWERS"),
            part(Kind::BotBrief, "BRIEF"),
        ];
        assert_eq!(
            assemble("words", &parts),
            "BRIEF\n\nANSWERS\n\nEARLIER\n\nFROM\nwords\n\nTABS\n\nPLUGIN"
        );
        assert_eq!(assemble("words", &[]), "words");
        // A message that is only a picture, and a writer with nothing to say.
        let quiet = part(Kind::PluginOpening("p".into()), "");
        assert_eq!(assemble("", &[quiet, parts[1].clone()]), "TABS");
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

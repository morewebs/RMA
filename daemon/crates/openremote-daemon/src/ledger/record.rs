//! What one chat has been told, as it is kept on disk beside the chat's
//! events. Sizes and part names, never the text of a part.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::Stretch;
use super::owed::Owed;
use super::parts::Part;

/// Why a part is to be told (again). The words are the ones plugins hear.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// The chat's first message.
    Startup,
    /// The chat had begun before there was anything to tell.
    Resume,
    /// The conversation started over.
    Clear,
    /// The App has shortened the conversation since.
    Compact,
}

impl Reason {
    pub fn word(self) -> &'static str {
        match self {
            Reason::Startup => "startup",
            Reason::Resume => "resume",
            Reason::Clear => "clear",
            Reason::Compact => "compact",
        }
    }
}

/// The record. A field an older or newer build does not write reads as "not
/// told", which costs one repeat and never a silence.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Record {
    /// The App's own name for the conversation the chat is in.
    conversation: Option<String>,
    /// The App's name for a conversation this chat has left. The App may name
    /// the new one only after the first message to it.
    left: Option<String>,
    /// Every conversation this chat has left, so the App's own history of one
    /// is known as this chat's.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    past: BTreeSet<String>,
    /// How often the App has shortened the conversation.
    pub(super) compactions: u64,
    /// How often the chat went on in a new conversation.
    pub(super) starts: u64,
    /// What each part last told, by its key.
    told: BTreeMap<String, Told>,
    pub(super) sizes: Sizes,
    /// The messages RMA itself owes the chat (`owed.rs`).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) owed: BTreeMap<String, Owed>,
    /// Someone stopped the chat or its turn, and it has not gone on since.
    pub(super) stopped: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Told {
    /// The conversation it went into; None until the App named one.
    conversation: Option<String>,
    compactions: u64,
    /// The user cleared the conversation since.
    cleared: bool,
    mark: Value,
}

/// How many characters RMA has added to what a chat's agent reads.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Sizes {
    /// The messages counted.
    messages: u64,
    /// The last message's parts.
    last: BTreeMap<String, u64>,
    /// Since the App's conversation began or was last compacted.
    conversation: Tally,
    /// Since the chat began, or since RMA started counting.
    total: Tally,
    /// RMA's tool list as the App was last sent it.
    pub(super) tool_list: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Tally {
    parts: BTreeMap<String, u64>,
    tool_results: u64,
}

impl Record {
    /// Why the part under `key` is to be told now, or None when the
    /// conversation still has it. `first`: no message has gone before.
    pub(super) fn due(&self, key: &str, conversation: Option<&str>, first: bool) -> Option<Reason> {
        match self.told.get(key) {
            None if first => Some(Reason::Startup),
            None => Some(Reason::Resume),
            Some(told) if told.cleared => Some(Reason::Clear),
            Some(told) if told.compactions < self.compactions => Some(Reason::Compact),
            Some(told) => match (told.conversation.as_deref(), conversation) {
                (Some(old), Some(new)) if old != new => Some(Reason::Clear),
                _ => None,
            },
        }
    }

    /// What the part under `key` last told.
    pub(super) fn mark(&self, key: &str) -> Option<&Value> {
        self.told.get(key).map(|told| &told.mark)
    }

    /// These parts reached the agent, in a message or beside a tool result.
    pub(super) fn settle(&mut self, parts: &[Part], conversation: Option<&str>, message: bool) {
        // Still the old name: `began` brings the new one.
        let conversation = conversation.filter(|name| self.left.as_deref() != Some(name));
        if let Some(name) = conversation {
            let old = self.conversation.replace(name.into());
            self.past.extend(old.filter(|old| old != name));
        }
        if message {
            self.sizes.messages += 1;
            self.sizes.last.clear();
        }
        for part in parts {
            let key = part.kind.key();
            let chars = part.text.chars().count() as u64;
            if chars > 0 {
                if message {
                    *self.sizes.last.entry(key.clone()).or_default() += chars;
                }
                for tally in [&mut self.sizes.conversation, &mut self.sizes.total] {
                    *tally.parts.entry(key.clone()).or_default() += chars;
                }
            }
            // One written for a conversation the chat has left since is not in
            // the new one.
            if let Some(due) = part.due.as_ref().filter(|due| due.starts == self.starts) {
                let told = Told {
                    conversation: conversation.map(String::from),
                    compactions: due.compactions,
                    cleared: false,
                    mark: due.mark.clone(),
                };
                self.told.insert(key, told);
            }
        }
    }

    pub(super) fn tool_result(&mut self, chars: u64) {
        for tally in [&mut self.sizes.conversation, &mut self.sizes.total] {
            tally.tool_results = tally.tool_results.saturating_add(chars);
        }
    }

    /// The App names the conversation the chat is in.
    pub(super) fn began(&mut self, name: &str) {
        for told in self.told.values_mut() {
            told.conversation.get_or_insert_with(|| name.into());
        }
        if self.left.as_deref() == Some(name) {
            return;
        }
        if let Some(old) = self.conversation.take().filter(|old| old != name) {
            self.past.insert(old);
            self.sizes.conversation = Tally::default();
        }
        self.conversation = Some(name.into());
        self.left = None;
    }

    pub(super) fn had(&self, conversation: &str) -> bool {
        self.conversation.as_deref() == Some(conversation) || self.past.contains(conversation)
    }

    pub(super) fn stretch(&self) -> Stretch {
        Stretch {
            starts: self.starts,
            compactions: self.compactions,
            conversation: self.conversation.clone(),
        }
    }

    pub(super) fn compacted(&mut self) {
        self.compactions += 1;
        self.sizes.conversation = Tally::default();
    }

    /// The chat goes on in a new conversation, which has been told nothing.
    pub(super) fn started_over(&mut self, old: Option<String>) {
        self.starts += 1;
        self.left = old.or(self.conversation.take());
        self.past.extend(self.left.clone());
        self.conversation = None;
        self.told.clear();
        self.sizes.conversation = Tally::default();
    }

    /// The user cleared the conversation the App is running.
    pub(super) fn cleared(&mut self, old: Option<String>) {
        let mut told = std::mem::take(&mut self.told);
        self.started_over(old);
        told.values_mut().for_each(|told| told.cleared = true);
        self.told = told;
    }
}

impl Sizes {
    /// The sizes as the console reads them.
    pub(super) fn view(&self) -> Value {
        json!({
            "messages": self.messages,
            "last": parts_view(&self.last),
            "conversation": self.conversation.view(),
            "total": self.total.view(),
            "tool_list": self.tool_list,
        })
    }
}

impl Tally {
    fn view(&self) -> Value {
        json!({"parts": parts_view(&self.parts), "tool_results": self.tool_results})
    }
}

fn parts_view(parts: &BTreeMap<String, u64>) -> Value {
    parts
        .iter()
        .map(|(key, chars)| match key.split_once(':') {
            Some((part, plugin)) => json!({"part": part, "plugin": plugin, "chars": chars}),
            None => json!({"part": key, "chars": chars}),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::parts::{Due, Kind};
    use super::*;

    fn opening(compactions: u64, starts: u64) -> Vec<Part> {
        let due = Due {
            compactions,
            starts,
            mark: Value::Null,
        };
        vec![Part::kept(
            Kind::PluginOpening("p".into()),
            "words".into(),
            due,
        )]
    }

    const KEY: &str = "plugin_opening:p";

    #[test]
    fn a_conversation_is_told_again_only_when_it_lost_the_words() {
        let mut chat = Record::default();
        assert_eq!(chat.due(KEY, None, true), Some(Reason::Startup));
        assert_eq!(chat.due(KEY, Some("a"), false), Some(Reason::Resume));
        chat.settle(&opening(0, 0), Some("a"), true);
        assert_eq!(chat.due(KEY, Some("a"), false), None);
        assert_eq!(chat.due(KEY, Some("b"), false), Some(Reason::Clear));
        chat.compacted();
        assert_eq!(chat.due(KEY, Some("a"), false), Some(Reason::Compact));
        // Shortened again while the plugin was answering.
        chat.compacted();
        chat.settle(&opening(1, 0), Some("a"), true);
        assert_eq!(chat.due(KEY, Some("a"), false), Some(Reason::Compact));
    }

    #[test]
    fn a_new_conversation_the_app_names_late_is_told_once() {
        let mut chat = Record::default();
        chat.settle(&opening(0, 0), Some("a"), true);
        chat.started_over(Some("a".into()));
        assert_eq!(chat.due(KEY, Some("a"), false), Some(Reason::Resume));
        // The store still has the old name when the message lands.
        chat.settle(&opening(0, 1), Some("a"), true);
        assert_eq!(chat.due(KEY, Some("b"), false), None);
        chat.began("b");
        assert_eq!(chat.due(KEY, Some("b"), false), None);
        assert_eq!(chat.due(KEY, Some("c"), false), Some(Reason::Clear));
    }

    #[test]
    fn a_chat_knows_every_conversation_it_has_had() {
        let mut chat = Record::default();
        chat.began("a");
        chat.began("b");
        chat.started_over(Some("b".into()));
        chat.began("c");
        chat.cleared(None);
        let kept: Record = serde_json::from_value(serde_json::to_value(&chat).unwrap()).unwrap();
        for name in ["a", "b", "c"] {
            assert!(kept.had(name), "{name}");
        }
        assert!(!kept.had("d"));
        let old: Record = serde_json::from_str(r#"{"conversation":"a"}"#).unwrap();
        assert!(old.had("a"), "a record from before still reads");
    }

    #[test]
    fn a_stretch_ends_when_the_agent_loses_what_was_said() {
        let mut chat = Record::default();
        let unnamed = chat.stretch();
        chat.began("a");
        let named = chat.stretch();
        assert!(unnamed.goes_on_in(&named));
        chat.began("a");
        assert!(named.goes_on_in(&chat.stretch()));
        // The App went on in another conversation without a word.
        chat.began("b");
        assert!(!named.goes_on_in(&chat.stretch()));
        let before = chat.stretch();
        chat.compacted();
        assert!(!before.goes_on_in(&chat.stretch()));
        let before = chat.stretch();
        chat.cleared(Some("b".into()));
        assert!(!before.goes_on_in(&chat.stretch()));
    }

    #[test]
    fn a_cleared_conversation_says_so_even_when_its_name_stays() {
        let mut chat = Record::default();
        chat.settle(&opening(0, 0), Some("a"), true);
        chat.cleared(Some("a".into()));
        assert_eq!(chat.due(KEY, Some("a"), false), Some(Reason::Clear));
        chat.settle(&opening(0, 1), Some("a"), true);
        chat.began("a");
        assert_eq!(chat.due(KEY, Some("a"), false), None);
    }

    #[test]
    fn sizes_are_per_part_for_the_message_the_conversation_and_the_chat() {
        let mut chat = Record::default();
        chat.settle(&opening(0, 0), Some("a"), true);
        chat.tool_result(100);
        // Beside a tool result: no message of its own.
        let beside = Part::once(Kind::PluginContext("p".into()), "é".into());
        chat.settle(&[beside], Some("a"), false);
        let view = chat.sizes.view();
        assert_eq!(view["messages"], 1);
        assert_eq!(
            view["last"],
            json!([{"part": "plugin_opening", "plugin": "p", "chars": 5}])
        );
        assert_eq!(view["conversation"]["tool_results"], 100);
        assert_eq!(view["conversation"]["parts"].as_array().unwrap().len(), 2);
        // A compaction empties the conversation, not the chat's total.
        chat.compacted();
        chat.settle(&[], Some("a"), true);
        let view = chat.sizes.view();
        assert_eq!(view["last"], json!([]));
        assert_eq!(
            view["conversation"],
            json!({"parts": [], "tool_results": 0})
        );
        assert_eq!(view["total"]["tool_results"], 100);
    }
}

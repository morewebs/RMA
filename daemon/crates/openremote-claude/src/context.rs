//! How full the conversation is, read from the frames of a turn.
//!
//! A turn is as many model calls as it has tool steps, and each call sends
//! the whole conversation again. The result frame's `usage` adds those calls
//! up, so it says what the turn cost and not how large the conversation is:
//! a turn of four calls measured 162,002 tokens there against the 40,691 its
//! last call saw. What the last call saw is the conversation's size.

use openremote_harness::anthropic_wire::context_used;
use serde_json::Value;

/// The model name the CLI puts on messages it wrote itself.
const OWN_WORDS: &str = "<synthetic>";

/// One reading: the tokens the model saw, and the window they sit in when
/// the App named it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reading {
    pub used: u64,
    pub window: Option<u64>,
}

/// Follows the chat's own model calls and reads the context off the last.
#[derive(Default)]
pub struct ContextMeter {
    /// The model the session started on, which alone keeps the long-window
    /// marking (`claude-x[1m]`) that the calls themselves leave out.
    session_model: Option<String>,
    /// The newest call of this turn: what it saw, and which model answered.
    latest: Option<(u64, Option<String>)>,
    /// The conversation was compacted during this turn.
    compacted: bool,
}

impl ContextMeter {
    pub fn started(&mut self, model: Option<&str>) {
        if let Some(model) = model {
            self.session_model = Some(model.to_string());
        }
    }

    /// An assistant frame of the chat's own thread. Several frames can share
    /// one message, and not each has to carry usage: one that names no input
    /// changes nothing.
    pub fn answered(&mut self, model: Option<&str>, usage: Option<&Value>) {
        if model == Some(OWN_WORDS) {
            return;
        }
        if let Some(used) = context_used(usage) {
            self.latest = Some((used, model.map(String::from)));
        }
    }

    /// The conversation just shrank, so what earlier calls saw is over.
    pub fn compacted(&mut self) {
        self.latest = None;
        self.compacted = true;
    }

    /// The reading a result frame closes its run with. Its own usage is used
    /// only when no call said what it saw, and never after a compaction: the
    /// sum then counts the conversation as it was before. No reading is
    /// better than that one, and the next turn brings a true one.
    pub fn turn_ended(
        &mut self,
        usage: Option<&Value>,
        model_usage: Option<&Value>,
    ) -> Option<Reading> {
        let compacted = std::mem::take(&mut self.compacted);
        let (used, model) = match self.latest.take() {
            Some(latest) => latest,
            None if compacted => return None,
            None => (context_used(usage)?, None),
        };
        let model = model.as_deref().or(self.session_model.as_deref());
        Some(Reading {
            used,
            window: self.window(model, model_usage),
        })
    }

    /// The window of `model` in a result's `modelUsage`. That map covers
    /// every model the process has used, subagents and an earlier choice of
    /// model included, so a window is only taken from the right entry.
    fn window(&self, model: Option<&str>, model_usage: Option<&Value>) -> Option<u64> {
        let entries = model_usage?.as_object()?;
        let size = |entry: &Value| {
            entry
                .get("contextWindow")
                .and_then(Value::as_u64)
                .filter(|size| *size > 0)
        };
        let Some(model) = model else {
            // Nobody named the model: one entry leaves no doubt.
            return match entries.values().collect::<Vec<_>>()[..] {
                [only] => size(only),
                _ => None,
            };
        };
        // The session's own spelling first: `claude-x[1m]` and `claude-x`
        // can both be here, with different windows.
        if let Some(session) = self.session_model.as_deref() {
            if plain(session) == plain(model) {
                if let Some(entry) = entries.get(session) {
                    return size(entry);
                }
            }
        }
        let mut sizes = entries
            .iter()
            .filter(|(name, entry)| {
                plain(name) == plain(model)
                    || entry.get("canonicalModel").and_then(Value::as_str) == Some(plain(model))
            })
            .filter_map(|(_, entry)| size(entry));
        let first = sizes.next()?;
        sizes.all(|other| other == first).then_some(first)
    }
}

/// A model's name without the CLI's marking for a longer window.
fn plain(model: &str) -> &str {
    model.split_once('[').map_or(model, |(name, _)| name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn window(session: Option<&str>, answered: Option<&str>, models: Value) -> Option<u64> {
        let mut meter = ContextMeter::default();
        meter.started(session);
        meter.answered(answered, Some(&json!({"input_tokens": 5})));
        let reading = meter
            .turn_ended(None, Some(&models))
            .expect("a call was read");
        assert_eq!(reading.used, 5);
        reading.window
    }

    #[test]
    fn the_window_is_the_one_of_the_model_that_answered() {
        let models = json!({
            "claude-opus-5-5": {"contextWindow": 200_000},
            "claude-haiku-5-5": {"contextWindow": 1_000_000}
        });
        let opus = Some("claude-opus-5-5");
        assert_eq!(window(opus, opus, models.clone()), Some(200_000));
        // A model picked since the start is the one that counts.
        assert_eq!(
            window(opus, Some("claude-haiku-5-5"), models.clone()),
            Some(1_000_000)
        );
        // A model the map does not name has no window, not someone else's.
        assert_eq!(window(None, Some("claude-other"), models.clone()), None);
        assert_eq!(window(None, None, models), None);
    }

    #[test]
    fn a_longer_window_is_told_apart_from_the_plain_one() {
        let models = json!({
            "claude-opus-5-5": {"contextWindow": 200_000},
            "claude-opus-5-5[1m]": {"contextWindow": 1_000_000}
        });
        let answered = Some("claude-opus-5-5");
        assert_eq!(
            window(Some("claude-opus-5-5[1m]"), answered, models.clone()),
            Some(1_000_000)
        );
        assert_eq!(window(answered, answered, models.clone()), Some(200_000));
        // Two sizes and nothing to choose by: say neither.
        assert_eq!(window(Some("claude-haiku-5-5"), answered, models), None);
        let long_only = json!({"claude-opus-5-5[1m]": {"contextWindow": 1_000_000}});
        assert_eq!(window(None, answered, long_only), Some(1_000_000));
    }

    #[test]
    fn a_provider_name_is_matched_by_the_model_it_stands_for() {
        let models = json!({
            "us.anthropic.claude-opus-5-5-v1:0":
                {"contextWindow": 200_000, "canonicalModel": "claude-opus-5-5"},
            "small": {"contextWindow": 100_000}
        });
        assert_eq!(window(None, Some("claude-opus-5-5"), models), Some(200_000));
    }

    #[test]
    fn a_window_that_was_not_reported_stays_unknown() {
        let answered = Some("m");
        assert_eq!(window(None, answered, json!({"m": {}})), None);
        assert_eq!(
            window(None, answered, json!({"m": {"contextWindow": 0}})),
            None
        );
        assert_eq!(window(None, answered, json!([])), None);
    }
}

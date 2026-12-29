//! What a harness process reports, in vocabulary the supervisor
//! understands. Nothing here knows about `seq` or the store - the
//! supervisor translates.

use openremote_core::{DecisionKind, DecisionOption};
use serde_json::Value;

/// What the harness asked the operator, plus how the console renders it.
/// `harness_ref` is the harness's own correlation id - the answer routes
/// back through the driver with it. `request` rides verbatim.
#[derive(Clone, Debug)]
pub struct ApprovalRequest {
    pub harness_ref: String,
    pub request: Value,
    pub spec: DecisionSpec,
}

/// The rendering spec for one harness ask: one concept (approval |
/// question), options in the harness's own words.
#[derive(Clone, Debug)]
pub struct DecisionSpec {
    pub kind: DecisionKind,
    pub options: Vec<DecisionOption>,
    pub tool_name: Option<String>,
    /// A one-line human summary (the command, the question).
    pub summary: Option<String>,
    /// Choice ids that interrupt the turn instead of continuing it (codex
    /// `cancel`; claude has none) - the supervisor skips the post-answer
    /// working transition for these.
    pub interrupts_turn: Vec<String>,
}

/// What a harness process told us. The pump turns these into sequenced
/// events; the turn boundary is always explicit - never guess turn state
/// from silence.
#[derive(Debug, Clone)]
pub enum DriverEvent {
    /// The harness is up and named its own conversation (claude
    /// `system/init`, codex `thread/start` result, pi `get_state`).
    Initialized {
        session_ref: String,
        model: Option<String>,
        permission_mode: Option<String>,
    },
    /// The App's own name for the turn that begins now, where it notes that
    /// name in its log (Codex).
    TurnNamed {
        id: String,
    },
    /// The command names the harness listed as the chat started (claude's
    /// `system/init` `slash_commands`) - how a running chat tells the
    /// daemon its cached command list is behind.
    CommandsListed {
        names: Vec<String>,
    },
    /// The harness named the model mid-conversation - a fact it only
    /// reveals when a turn runs (opencode's `session.next.step.started`).
    /// Repeated reports fold idempotently; a None model is never a change.
    ModelReported {
        model: String,
    },
    /// What the App itself calls this conversation, as it names or renames
    /// it. It replaces the start of the first message, and never a name the
    /// user chose.
    TitleReported {
        title: String,
    },
    /// The harness refused a live settings change, in one sentence. A
    /// driver that cannot apply the change says so instead of pretending,
    /// and the sentence is what the user reads.
    SettingsRefused {
        message: String,
    },
    AssistantText {
        text: String,
    },
    TextDelta {
        text: String,
    },
    /// The harness's own reasoning for the turn, when it shares it -
    /// claude's `thinking` content blocks and `thinking_delta` stream
    /// events; codex reasoning items on models that emit them. Its words,
    /// never ours; the console shows it dim and collapsible.
    ReasoningText {
        text: String,
    },
    ReasoningDelta {
        text: String,
    },
    /// Words (one of the four above) of a native subagent, where the harness
    /// shares them: shown in the chat, but not its own agent's.
    OfSubagent(Box<DriverEvent>),
    /// The turn's thinking-token count, verbatim - claude's own
    /// `usage.output_tokens_details.thinking_tokens`.
    ThinkingTokens {
        tokens: u64,
    },
    ToolStarted {
        tool_use_id: String,
        name: String,
        input: Value,
        /// Parent tool call id when emitted by a native subagent.
        parent_call_id: Option<String>,
    },
    ToolResult {
        tool_use_id: String,
        name: String,
        text: String,
        is_error: bool,
        /// Pictures in the result (an MCP tool's image content, like a
        /// browser screenshot), as the wire carried them.
        images: Vec<crate::Image>,
        /// Parent tool call id when emitted by a native subagent.
        parent_call_id: Option<String>,
    },
    ApprovalRequested {
        approval: ApprovalRequest,
    },
    /// What the App said of a command it runs, for the list of running tasks.
    /// It is never part of the transcript.
    Task(crate::tasks::TaskReport),
    /// The App closed a request without a reply from this console.
    DecisionClosed {
        harness_ref: String,
    },
    /// The agent took up work again by itself after its turn was over, for
    /// one because a command it left in the background has ended (Claude
    /// Code). Sent before the words and calls that follow; the end of this
    /// work is a [`Self::TurnCompleted`] like any other.
    WentOn,
    /// The turn boundary. `subtype` is the harness's own outcome string
    /// verbatim (claude `result.subtype`, codex `turn.status`, …); `coarse`
    /// is the grid-facing enum. `error_message` is the harness's own
    /// failure explanation when the turn failed (codex `turn.error.message`).
    TurnCompleted {
        subtype: String,
        coarse: openremote_core::TurnOutcome,
        is_error: bool,
        error_message: Option<String>,
    },
    /// The harness reported the conversation's context size - its own
    /// numbers for its latest model call (claude's assistant `usage`, codex
    /// `thread/tokenUsage/updated`), never a sum over several.
    /// `window` is only set where the harness reports it (claude's
    /// `modelUsage[].contextWindow`, codex's `modelContextWindow`).
    ContextUsed {
        used: u64,
        window: Option<u64>,
    },
    /// The harness reported the turn's own cost in USD - claude's
    /// `total_cost_usd` on the result frame, verbatim. None where the
    /// harness doesn't report money.
    TurnCost {
        cost_usd: f64,
    },
    /// The login the chat runs on is over, as the App's own service said. It
    /// follows the end of the turn that found out.
    SignedOut,
    /// Something the user has to know that the App said beside its stream, in
    /// one sentence. The turn goes on.
    Problem {
        message: String,
    },
    /// The App's model did not answer, and the App tries again by itself.
    /// `reason` is in its own words; `wait_ms` is how long until it does,
    /// where it says. Nothing else happens in the chat meanwhile.
    Retrying {
        reason: String,
        wait_ms: Option<u64>,
    },
    /// The App's guess at what the user writes next, after its turn is over.
    /// Only an offer: nothing is ever sent because of it.
    PromptSuggested {
        text: String,
    },
    /// The harness compacted the conversation (claude's own
    /// `compact_boundary` marker, codex `thread/compacted`).
    Compacted,
    /// Harness stderr, line by line - diagnostics ride with everything.
    Stderr {
        line: String,
    },
    /// The session's process is gone (print-mode harnesses omit this per
    /// prompt; it only fires when the session itself is done).
    StdoutClosed,
}

impl DriverEvent {
    /// Whether the model wrote or thought this.
    pub fn is_words(&self) -> bool {
        matches!(
            self,
            Self::AssistantText { .. }
                | Self::TextDelta { .. }
                | Self::ReasoningText { .. }
                | Self::ReasoningDelta { .. }
        )
    }

    /// These words, marked when a subagent said them.
    pub fn of_subagent(self, subagent: bool) -> Self {
        if subagent {
            Self::OfSubagent(Box::new(self))
        } else {
            self
        }
    }
}

/// Hand one line of an App's stderr to the supervisor without ever waiting.
///
/// The queue a stderr line goes into is the bounded one that also carries
/// the App's real events, and while a chat starts nothing reads it yet. A
/// reader that waited for room there would stop reading the pipe; the App
/// would then block on its own log output and never answer the start. So a
/// line that finds no room is dropped, and log lines never take more than
/// half the queue, which keeps the other half for the events a start
/// depends on. Stderr is kept for diagnosis only, and only its last lines
/// are ever quoted.
///
/// Returns `false` once the receiver is gone.
pub fn offer_stderr(tx: &tokio::sync::mpsc::Sender<DriverEvent>, line: String) -> bool {
    if tx.is_closed() {
        return false;
    }
    if tx.capacity() <= tx.max_capacity() / 2 {
        return true;
    }
    !matches!(
        tx.try_send(DriverEvent::Stderr { line }),
        Err(tokio::sync::mpsc::error::TrySendError::Closed(_))
    )
}

/// A log line as plain text: terminal colour and cursor sequences removed,
/// along with any other control character, so a line an App wrote for a
/// terminal reads cleanly when it is quoted in an error.
#[must_use]
pub fn without_ansi(line: &str) -> String {
    let mut plain = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            if c == '\t' || !c.is_control() {
                plain.push(c);
            }
            continue;
        }
        match chars.peek() {
            // CSI: parameters, then one final byte in `@`..=`~`.
            Some('[') => {
                chars.next();
                for c in chars.by_ref() {
                    if ('@'..='~').contains(&c) {
                        break;
                    }
                }
            }
            // OSC: text up to BEL or the two-character string terminator.
            Some(']') => {
                chars.next();
                while let Some(c) = chars.next() {
                    if c == '\u{7}' {
                        break;
                    }
                    if c == '\u{1b}' {
                        chars.next_if_eq(&'\\');
                        break;
                    }
                }
            }
            // Any other escape is the escape and one character.
            Some(_) => {
                chars.next();
            }
            None => {}
        }
    }
    plain
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn stderr_never_waits_and_leaves_room_for_real_events() {
        let (tx, mut rx) = tokio::sync::mpsc::channel(8);
        // Nothing reads the queue, as while a chat starts. Every offer
        // returns at once, however many lines there are.
        for n in 0..1000 {
            assert!(offer_stderr(&tx, format!("line {n}")));
        }
        // Half the queue is still free for the events a start depends on.
        assert_eq!(tx.capacity(), 4);
        tx.try_send(DriverEvent::StdoutClosed)
            .expect("room for a real event");
        let mut lines = 0;
        while let Ok(event) = rx.try_recv() {
            if matches!(event, DriverEvent::Stderr { .. }) {
                lines += 1;
            }
        }
        assert_eq!(lines, 4);
        drop(rx);
        assert!(!offer_stderr(&tx, "late".into()), "the receiver is gone");
    }

    #[test]
    fn terminal_sequences_are_removed_from_a_log_line() {
        assert_eq!(
            without_ansi("\u{1b}[2m12:00\u{1b}[0m \u{1b}[32m INFO\u{1b}[0m start"),
            "12:00  INFO start"
        );
        assert_eq!(
            without_ansi("\u{1b}]0;title\u{7}ready\u{1b}]8;;x\u{1b}\\."),
            "ready."
        );
        assert_eq!(without_ansi("tab\there\r"), "tab\there");
        assert_eq!(without_ansi("plain"), "plain");
    }
}

//! What a teammate does in a chat that is handed to them: write, steer, stop
//! the reply, manage the queue and answer the App. It is kept apart from the
//! questions that read, so that reading can change nothing.
//!
//! A sealed question can be sent again by whoever carries it. So an act names
//! the word this computer gave out with the last reads, which is new after
//! every restart, and an id of its own: the same act twice is done once.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use openremote_core::model::QuestionReply;
use openremote_core::{DecisionId, ReceiptStatus, SessionId};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use super::Hand;
use crate::receipts::{MutationKind, ReceiptError, ReceiptOutcome, hash_payload};
use crate::supervisor::{DecisionReply, Supervisor, SupervisorError, lock_recovering};

/// How long an act is waited for. The gateway gives up after 30 seconds; the
/// act goes on, and asking again with its id tells how it went.
const ACT_WITHIN: Duration = Duration::from_secs(20);
/// The longest message, in bytes. It has to fit in one sealed question.
const MAX_TEXT: usize = 48 * 1024;
const MAX_ID: usize = 64;
/// How many acts one word is good for. Far fewer than the receipts kept, so
/// an act is not forgotten while its word still counts.
const ACTS_A_WORD: usize = 1000;

#[derive(Debug, Deserialize)]
pub(super) struct Asked {
    /// The word from the last read.
    token: String,
    request_id: String,
    #[serde(flatten)]
    act: Act,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
enum Act {
    Send {
        text: String,
    },
    Queue {
        text: String,
    },
    Unqueue {
        item: String,
    },
    /// Sends a queued message into the running turn.
    SteerQueued {
        item: String,
    },
    Steer {
        text: String,
        #[serde(default)]
        dismiss_questions: bool,
    },
    Interrupt,
    ResumeQueue,
    Answer {
        decision: String,
        #[serde(default)]
        choice: Option<String>,
        #[serde(default)]
        reply: Option<QuestionReply>,
    },
}

/// The word that acts in one shared chat must name, and the acts that named it.
pub(super) struct Word {
    word: String,
    seen: HashSet<String>,
}

impl Default for Word {
    fn default() -> Self {
        Self {
            word: Uuid::new_v4().simple().to_string(),
            seen: HashSet::new(),
        }
    }
}

impl Word {
    pub(super) fn now(&self) -> &str {
        &self.word
    }

    /// Whether `token` counts and this act named it before. None: it is not
    /// the word any more.
    fn hear(&mut self, token: &str, id: &str) -> Option<bool> {
        if token != self.word {
            return None;
        }
        let again = !self.seen.insert(id.to_string());
        if !again && self.seen.len() > ACTS_A_WORD {
            *self = Self::default();
        }
        Some(again)
    }
}

fn refused(code: &str, why: &str) -> Value {
    json!({"ok": false, "code": code, "error": why})
}

pub(super) fn not_a_hand() -> Value {
    refused("cannot_reply", "This chat is not handed to you any more.")
}

/// Does what `hand` asks in the chat, once, and says how it went.
pub(super) async fn act(
    supervisor: Arc<Supervisor>,
    session: SessionId,
    share: Uuid,
    word: &Mutex<Word>,
    hand: Hand,
    asked: Asked,
) -> Value {
    let Asked {
        token,
        request_id,
        act,
    } = asked;
    let plain = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_');
    if request_id.is_empty() || request_id.len() > MAX_ID || !request_id.bytes().all(plain) {
        return refused("invalid", "The request has no usable id.");
    }
    if let Act::Send { text } | Act::Queue { text } | Act::Steer { text, .. } = &act {
        if text.trim().is_empty() {
            return refused("invalid", "There is nothing to send.");
        }
        if text.len() > MAX_TEXT {
            return refused(
                "too_long",
                "This message is too long for a teammate's chat.",
            );
        }
    }
    // Never the id of a request of this computer's own.
    let id = format!("hand-{}-{request_id}", share.simple());
    let Some(again) = lock_recovering(word).hear(&token, &id) else {
        return refused("stale", "The chat has to be read again first.");
    };
    let kind = match &act {
        Act::Send { .. } => MutationKind::Prompt,
        Act::Interrupt => MutationKind::Stop,
        Act::Steer { .. } | Act::SteerQueued { .. } => MutationKind::Steer,
        Act::Answer { .. } => MutationKind::DecisionAnswer,
        Act::Queue { .. } | Act::Unqueue { .. } | Act::ResumeQueue => MutationKind::Other,
    };
    let hash = hash_payload(format!("{} {act:?}", hand.account_id).as_bytes());
    match supervisor.begin_receipt(&id, kind, Some(session), Some(hash)) {
        // Its receipt is gone, so nobody can say what became of it.
        Ok(ReceiptOutcome::Recorded(_)) if again => {
            supervisor.fail_receipt(&id, "sent again too late");
            return refused("stale", "The chat has to be read again first.");
        }
        Ok(ReceiptOutcome::Recorded(_)) => {}
        Ok(ReceiptOutcome::Duplicate(entry)) => {
            return match entry.receipt.status {
                ReceiptStatus::Completed => json!({"ok": true}),
                ReceiptStatus::Accepted => pending(),
                ReceiptStatus::Failed => refused(
                    "failed",
                    entry
                        .receipt
                        .error
                        .as_deref()
                        .unwrap_or("That did not work."),
                ),
            };
        }
        Ok(ReceiptOutcome::Conflict { reason, .. }) => return refused("conflict", &reason),
        Err(ReceiptError::InvalidRequestId(_)) => {
            return refused("invalid", "The request has no usable id.");
        }
        Err(err) => {
            eprintln!("shared chats: {err}");
            return refused("failed", "The other computer could not record the request.");
        }
    }
    // On a task of its own: a teammate who loses the line must not leave a
    // turn open and unsent.
    let work = tokio::spawn(async move {
        let done = run(&supervisor, &session, &hand.email, act).await;
        match done {
            Ok(()) => {
                supervisor.complete_receipt(&id, Some(json!({"ok": true})));
                json!({"ok": true})
            }
            Err(err) => {
                let why = err.to_string();
                supervisor.fail_receipt(&id, why.clone());
                refused("failed", &why)
            }
        }
    });
    match tokio::time::timeout(ACT_WITHIN, work).await {
        Ok(Ok(done)) => done,
        Ok(Err(_)) => refused("failed", "The request stopped early."),
        Err(_) => pending(),
    }
}

fn pending() -> Value {
    refused("pending", "The other computer is still working on it.")
}

async fn run(
    supervisor: &Arc<Supervisor>,
    id: &SessionId,
    email: &str,
    act: Act,
) -> Result<(), SupervisorError> {
    match act {
        Act::Send { text } => supervisor.prompt_by(id, &text, email).await,
        Act::Queue { text } => supervisor.queue_add_by(id, &text, email).await.map(drop),
        Act::Unqueue { item } => supervisor.queue_remove(id, &item).await.map(drop),
        Act::SteerQueued { item } => supervisor.queue_steer(id, &item).await,
        Act::Steer {
            text,
            dismiss_questions,
        } => {
            supervisor
                .steer_by(id, &text, email, dismiss_questions)
                .await
        }
        Act::Interrupt => supervisor.interrupt(id).await,
        Act::ResumeQueue => supervisor.queue_resume(id).await.map(drop),
        Act::Answer {
            decision,
            choice,
            reply,
        } => {
            let answer = match (choice, reply) {
                (Some(choice), None) => DecisionReply::Choice(choice),
                (None, Some(reply)) => DecisionReply::Question(reply),
                _ => return Err(SupervisorError::Conflict("Send one answer.".into())),
            };
            // Another chat's request is as good as none.
            let decision = DecisionId::parse(&decision)
                .filter(|decision| supervisor.decision_session(decision) == Some(*id))
                .ok_or_else(|| SupervisorError::NotFound("This request is gone.".into()))?;
            supervisor
                .answer_decision_by(&decision, answer, Some(email))
                .await
                .map(drop)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_act_counts_once_and_only_with_the_current_word() {
        let mut word = Word::default();
        let now = word.now().to_string();
        assert_eq!(word.hear("another", "a"), None);
        assert_eq!(word.hear(&now, "a"), Some(false));
        assert_eq!(word.hear(&now, "a"), Some(true));
        for n in 0..ACTS_A_WORD {
            word.hear(&now, &format!("n{n}"));
        }
        assert_ne!(word.now(), now, "a word wears out");
        assert_eq!(word.hear(&now, "a"), None);
    }

    #[test]
    fn a_question_that_reads_is_no_act() {
        let act = |value: Value| serde_json::from_value::<Asked>(value);
        assert!(act(json!({"q": "read"})).is_err());
        assert!(act(json!({"token": "t", "request_id": "r", "do": "delete"})).is_err());
        assert!(act(json!({"token": "t", "request_id": "r", "do": "interrupt"})).is_ok());
    }
}

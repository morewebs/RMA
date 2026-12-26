use std::collections::HashMap;

use openremote_core::{
    Decision, DecisionId, DecisionKind, Session, SessionId, SessionStatus, Store,
};
use serde::Serialize;
use serde_json::Value;

#[derive(Serialize)]
pub(crate) struct SessionIndexRow {
    #[serde(flatten)]
    session: Session,
    // Null is authoritative; an older daemon omits the field entirely.
    attention: Option<Attention>,
    // The next event sequence, read under the same store lock as attention.
    attention_head: u64,
}

#[derive(Serialize)]
pub(crate) struct Attention {
    id: DecisionId,
    kind: DecisionKind,
    since: i64,
    count: usize,
    text: Option<String>,
    // A subagent's request can wait while the chat's own turn runs, so the
    // chat need not be Waiting for it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    from_subagent: bool,
}

/// What each live chat waits on a person for. A chat that is not in here, or
/// has None, waits for nothing.
pub(crate) fn waiting_on(store: &Store) -> HashMap<SessionId, Option<Attention>> {
    let sessions = store.sessions();
    let mut live: HashMap<_, (SessionStatus, Option<(&Decision, usize)>)> = sessions
        .iter()
        .filter(|session| session.status.is_alive())
        .map(|session| (session.id, (session.status, None)))
        .collect();

    // One pass, only while any chat is live. Closed and optional requests
    // never enter the projection, nor do decisions for a stopped chat. A chat
    // that is not Waiting can still have a subagent that is.
    if !live.is_empty() {
        for decision in store.blocking_decisions() {
            let Some((status, slot)) = live.get_mut(&decision.session_id) else {
                continue;
            };
            if *status != SessionStatus::Waiting && !decision.from_subagent() {
                continue;
            }
            let (oldest, count) = slot.unwrap_or((decision, 0));
            let first = if (decision.created_at, decision.id) < (oldest.created_at, oldest.id) {
                decision
            } else {
                oldest
            };
            *slot = Some((first, count + 1));
        }
    }

    live.into_iter()
        .map(|(id, (_, first))| {
            let attention = first.map(|(decision, count)| Attention {
                id: decision.id,
                kind: decision.kind,
                since: decision.created_at,
                count,
                text: (decision.kind == DecisionKind::Question)
                    .then(|| question_preview(&decision.harness_request))
                    .flatten(),
                from_subagent: decision.from_subagent(),
            });
            (id, attention)
        })
        .collect()
}

pub(super) fn session_index(store: &Store) -> Vec<SessionIndexRow> {
    let mut waiting = waiting_on(store);
    store
        .sessions()
        .into_iter()
        .map(|session| SessionIndexRow {
            session: session.clone(),
            attention_head: store.head(&session.id),
            attention: waiting.remove(&session.id).flatten(),
        })
        .collect()
}

fn question_preview(request: &Value) -> Option<String> {
    let input = request.get("input").unwrap_or(request);
    let first = input
        .get("questions")
        .or_else(|| request.get("questions"))
        .map(|questions| &questions[0])
        .unwrap_or(&Value::Null);
    [
        &first["question"],
        &first["header"],
        &input["question"],
        &request["question"],
        &input["title"],
        &request["title"],
    ]
    .into_iter()
    .filter_map(Value::as_str)
    .find_map(preview_text)
}

// Bound the list payload but leave layout truncation to the client. Do not
// draw raw approval inputs, which can contain commands, file paths or secrets.
fn preview_text(text: &str) -> Option<String> {
    const LIMIT: usize = 240;
    let mut normalized = text
        .split_whitespace()
        .flat_map(|word| [' '].into_iter().chain(word.chars()))
        .skip(1);
    let mut preview: String = normalized.by_ref().take(LIMIT).collect();
    if normalized.next().is_some() {
        preview.push('…');
    }
    (!preview.is_empty()).then_some(preview)
}

#[cfg(test)]
mod tests {
    use super::*;
    use openremote_core::{DecisionState, EventPayload};
    use serde_json::json;

    #[test]
    fn the_next_blocker_replaces_a_retired_one_without_a_status_change() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(dir.path().to_path_buf()).unwrap();
        let id = SessionId::new();
        let session = serde_json::from_value(json!({
            "id": id, "harness": "codex", "status": "waiting", "created_at": 0, "updated_at": 0
        }))
        .unwrap();
        store
            .append(id, EventPayload::SessionCreated { session })
            .unwrap();
        let mut add = |since, kind, request| {
            let decision = Decision {
                id: DecisionId::new(),
                session_id: id,
                turn: 1,
                kind,
                state: DecisionState::Pending,
                harness_request: request,
                harness_ref: None,
                tool_name: None,
                options: vec![],
                created_at: since,
                answer: None,
            };
            let decision_id = decision.id;
            store
                .append(id, EventPayload::DecisionRequested { decision })
                .unwrap();
            decision_id
        };
        let approval = add(
            30,
            DecisionKind::Approval,
            json!({"command": "private input"}),
        );
        let first = add(
            20,
            DecisionKind::Question,
            json!({"question": "Which database?"}),
        );
        add(
            10,
            DecisionKind::Question,
            json!({"openremote_nonblocking_question": true}),
        );

        let row = session_index(&store).pop().unwrap();
        let first_attention = row.attention.unwrap();
        assert_eq!(first_attention.id, first);
        assert_eq!(first_attention.count, 2);
        store
            .append(
                id,
                EventPayload::DecisionRetired {
                    decision_id: first,
                    by: None,
                },
            )
            .unwrap();

        let next = session_index(&store).pop().unwrap();
        assert_eq!(next.session.status, SessionStatus::Waiting);
        assert!(next.attention_head > row.attention_head);
        let next_attention = next.attention.unwrap();
        assert_eq!(next_attention.id, approval);
        assert_eq!(next_attention.count, 1);
        assert_eq!(next_attention.text, None);
    }

    #[test]
    fn a_subagents_request_is_listed_while_the_chats_own_turn_runs() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(dir.path().to_path_buf()).unwrap();
        let id = SessionId::new();
        let session = serde_json::from_value(json!({
            "id": id, "harness": "codex", "status": "working", "created_at": 0, "updated_at": 0
        }))
        .unwrap();
        store
            .append(id, EventPayload::SessionCreated { session })
            .unwrap();
        let mut ask = |since: i64, request: Value| {
            let decision: Decision = serde_json::from_value(json!({
                "id": DecisionId::new(), "session_id": id, "turn": 1, "kind": "approval",
                "state": "pending", "harness_request": request, "options": [],
                "created_at": since
            }))
            .unwrap();
            let decision_id = decision.id;
            store
                .append(id, EventPayload::DecisionRequested { decision })
                .unwrap();
            decision_id
        };
        ask(10, json!({}));
        let childs = ask(20, json!({"openremote_from_subagent": true}));

        let attention = session_index(&store).pop().unwrap().attention.unwrap();
        assert_eq!((attention.id, attention.count), (childs, 1));
        assert!(attention.from_subagent);

        store
            .append(
                id,
                EventPayload::SessionStatusChanged {
                    status: SessionStatus::Stopped,
                    reason: None,
                },
            )
            .unwrap();
        assert!(session_index(&store).pop().unwrap().attention.is_none());
    }

    #[test]
    fn previews_use_question_words_and_omit_native_input_and_options() {
        let request = json!({
            "input": {"questions": [{
                "question": "  Which storage?\n Use a local file or a shared server.  ",
                "options": [{"label": "Private"}],
            }], "command": "private command"}
        });
        assert_eq!(
            question_preview(&request).as_deref(),
            Some("Which storage? Use a local file or a shared server.")
        );
        assert_eq!(
            question_preview(&json!({"command": "not a question"})),
            None
        );
    }

    #[test]
    fn previews_bound_unicode_without_breaking_it() {
        let preview = preview_text(&"界".repeat(300)).unwrap();
        assert_eq!(preview.chars().count(), 241);
        assert!(preview.ends_with('…'));
    }
}

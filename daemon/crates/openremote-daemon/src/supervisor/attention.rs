use std::collections::HashMap;

use openremote_core::{Decision, DecisionId, DecisionKind, Session, SessionStatus, Store};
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
struct Attention {
    id: DecisionId,
    kind: DecisionKind,
    since: i64,
    count: usize,
    text: Option<String>,
}

pub(super) fn session_index(store: &Store) -> Vec<SessionIndexRow> {
    let sessions = store.sessions();
    let mut waiting: HashMap<_, Option<(&Decision, usize)>> = sessions
        .iter()
        .filter(|session| session.status == SessionStatus::Waiting)
        .map(|session| (session.id, None))
        .collect();

    // One pass, only while any chat is waiting. Closed and optional requests
    // never enter the projection, nor do decisions for a stopped chat.
    if !waiting.is_empty() {
        for decision in store.blocking_decisions() {
            let Some(slot) = waiting.get_mut(&decision.session_id) else {
                continue;
            };
            let (oldest, count) = slot.unwrap_or((decision, 0));
            let first = if (decision.created_at, decision.id) < (oldest.created_at, oldest.id) {
                decision
            } else {
                oldest
            };
            *slot = Some((first, count + 1));
        }
    }

    sessions
        .into_iter()
        .map(|session| SessionIndexRow {
            session: session.clone(),
            attention_head: store.head(&session.id),
            attention: waiting
                .remove(&session.id)
                .flatten()
                .map(|(decision, count)| Attention {
                    id: decision.id,
                    kind: decision.kind,
                    since: decision.created_at,
                    count,
                    text: (decision.kind == DecisionKind::Question)
                        .then(|| question_preview(&decision.harness_request))
                        .flatten(),
                }),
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
    use openremote_core::{DecisionState, EventPayload, SessionId};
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
            .append(id, EventPayload::DecisionRetired { decision_id: first })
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

//! `GET /sessions/{id}/history`: a bounded read of a chat's log, for private
//! and synced chats alike. With no `from` it gives the newest events. With
//! one it gives the first events from there on, and `next_seq` is where the
//! read after it starts. `readable=true` gives only what a transcript shows,
//! each message once, and `limit` then counts those entries instead of the
//! pieces a reply was streamed in.

use super::*;

const LOCAL_HISTORY_BYTES: usize = 4 * 1024 * 1024;

#[derive(Deserialize, Default)]
pub(super) struct HistoryQuery {
    #[serde(default)]
    from: Option<u64>,
    #[serde(default)]
    limit: Option<usize>,
    #[serde(default)]
    readable: bool,
}

pub(super) async fn get_session_history(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    axum::extract::Query(query): axum::extract::Query<HistoryQuery>,
) -> Response {
    let Some(session_id) = SessionId::parse(&id) else {
        return error(StatusCode::BAD_REQUEST, "bad session id");
    };
    let session = match app.supervisor.session(&session_id) {
        Ok(session) => session,
        Err(err) => return supervisor_error(err),
    };
    let (lines, head) = {
        let store = crate::supervisor::lock_recovering(&app.store);
        match query.from {
            Some(from) => store.raw_range(&session_id, from, LOCAL_HISTORY_BYTES),
            None => store.raw_tail(&session_id, LOCAL_HISTORY_BYTES),
        }
        .unwrap_or_default()
    };
    let events: Vec<Value> = lines
        .iter()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect();
    let limit = query.limit.map(|limit| limit.clamp(1, 2000));
    let page = page(events, limit, query.from.is_some(), query.readable);
    Json(json!({
        "session": session,
        "head": head,
        "events": page.events,
        "next_seq": page.next_seq.unwrap_or(head),
        "decisions": app.supervisor.decisions(&session_id),
    }))
    .into_response()
}

struct Page {
    events: Vec<Value>,
    /// Where the read after this one starts. None: nothing was read.
    next_seq: Option<u64>,
}

fn seq_of(event: &Value) -> u64 {
    event.get("seq").and_then(Value::as_u64).unwrap_or(0)
}

/// `limit` of these events: the first ones when reading `forward`, the
/// newest otherwise.
fn page(events: Vec<Value>, limit: Option<usize>, forward: bool, readable_only: bool) -> Page {
    let after_all = events.last().map(|event| seq_of(event) + 1);
    let mut events = if readable_only {
        readable(events)
    } else {
        events
    };
    let limit = limit.unwrap_or(usize::MAX);
    let counts = |event: &Value| !readable_only || kind(event) != "turn.started";
    let mut next_seq = after_all;
    if forward {
        let mut counted = 0;
        let end = events.iter().position(|event| {
            if counts(event) {
                counted += 1;
            }
            counted > limit
        });
        if let Some(end) = end {
            next_seq = Some(seq_of(&events[end]));
            events.truncate(end);
        }
    } else {
        let mut counted = 0;
        let before = events.iter().rposition(|event| {
            if counts(event) {
                counted += 1;
            }
            counted > limit
        });
        if let Some(before) = before {
            events.drain(..=before);
        }
    }
    Page { events, next_seq }
}

fn kind(event: &Value) -> &str {
    event.get("type").and_then(Value::as_str).unwrap_or("")
}

/// The events a transcript is made of. The pieces of a reply whose whole
/// text follows are left out. Those of a reply that was never finished
/// become one piece, in the place of the first. Counters, reasoning and
/// ordinary status changes go.
fn readable(events: Vec<Value>) -> Vec<Value> {
    let mut out: Vec<Option<Value>> = Vec::with_capacity(events.len());
    // Where the reply being streamed has its place in `out`.
    let mut open: Option<usize> = None;
    for event in events {
        match kind(&event) {
            "message.delta" => {
                let joined = open.and_then(|at| out[at].as_mut());
                match joined {
                    Some(first) => {
                        let piece = event.get("text").and_then(Value::as_str).unwrap_or("");
                        if let Some(Value::String(text)) = first.get_mut("text") {
                            text.push_str(piece);
                        }
                    }
                    None => {
                        open = Some(out.len());
                        out.push(Some(event));
                    }
                }
                continue;
            }
            "message.added" => {
                let role = event.pointer("/message/role").and_then(Value::as_str);
                if let (Some(at), Some("assistant")) = (open.take(), role) {
                    out[at] = None;
                }
            }
            "turn.started" | "turn.completed" => open = None,
            "tool.started" | "tool.result" | "daemon.error" | "note.added"
            | "decision.requested" | "decision.responded" => {}
            "session.status_changed" => {
                let status = event.get("status").and_then(Value::as_str);
                let plain = event.get("reason").and_then(Value::as_str).is_none()
                    && !matches!(status, Some("failed" | "stopped"));
                if plain {
                    continue;
                }
            }
            _ => continue,
        }
        out.push(Some(event));
    }
    out.into_iter().flatten().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(seq: u64, mut event: Value) -> Value {
        event["seq"] = json!(seq);
        event
    }

    fn said(seq: u64, role: &str, text: &str) -> Value {
        ev(
            seq,
            json!({"type": "message.added", "message": {"role": role, "text": text}}),
        )
    }

    fn piece(seq: u64, text: &str) -> Value {
        ev(seq, json!({"type": "message.delta", "text": text}))
    }

    fn seqs(events: &[Value]) -> Vec<u64> {
        events.iter().map(seq_of).collect()
    }

    /// Two turns, the second still running.
    fn log() -> Vec<Value> {
        vec![
            said(0, "user", "hi"),
            ev(1, json!({"type": "turn.started"})),
            piece(2, "hel"),
            ev(3, json!({"type": "thinking.tokens", "tokens": 4})),
            piece(4, "lo"),
            said(5, "assistant", "hello"),
            ev(6, json!({"type": "turn.completed"})),
            ev(
                7,
                json!({"type": "session.status_changed", "status": "idle"}),
            ),
            said(8, "user", "more"),
            ev(9, json!({"type": "turn.started"})),
            piece(10, "so "),
            ev(11, json!({"type": "tool.started", "name": "Read"})),
            piece(12, "far"),
        ]
    }

    #[test]
    fn a_readable_page_counts_messages_and_not_the_pieces_they_came_in() {
        let all = page(log(), None, false, true);
        assert_eq!(seqs(&all.events), [0, 1, 5, 6, 8, 9, 10, 11]);
        assert_eq!(all.events[6]["text"], "so far");
        assert_eq!(all.next_seq, Some(13));
        // The newest three entries: the turn's start comes along uncounted.
        let newest = page(log(), Some(3), false, true);
        assert_eq!(seqs(&newest.events), [8, 9, 10, 11]);
        assert_eq!(newest.next_seq, Some(13));
    }

    #[test]
    fn reading_on_from_a_place_skips_nothing() {
        for readable_only in [true, false] {
            let whole = page(log(), None, true, readable_only);
            for limit in 1..6 {
                let mut from = 0;
                let mut read = Vec::new();
                while from < 13 {
                    let rest = log().into_iter().filter(|e| seq_of(e) >= from).collect();
                    let next = page(rest, Some(limit), true, readable_only);
                    let to = next.next_seq.unwrap();
                    assert!(to > from, "no progress from {from}");
                    read.extend(seqs(&next.events));
                    from = to;
                }
                for seq in seqs(&whole.events) {
                    assert!(read.contains(&seq), "{seq} is missing at limit {limit}");
                }
            }
        }
    }

    #[test]
    fn raw_events_keep_every_piece_and_nothing_read_has_no_next_place() {
        let raw = page(log(), Some(2), false, false);
        assert_eq!(seqs(&raw.events), [11, 12]);
        let first = page(log(), Some(2), true, false);
        assert_eq!(seqs(&first.events), [0, 1]);
        assert_eq!(first.next_seq, Some(2));
        assert_eq!(page(Vec::new(), Some(2), true, true).next_seq, None);
    }
}

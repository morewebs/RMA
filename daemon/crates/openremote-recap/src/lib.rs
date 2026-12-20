//! Local, counts-only Week in review. No I/O or wall clock: the daemon gives
//! the recorder typed events, a session's origin, and times in Unix seconds.

mod capture;
mod changes;
mod model;

pub use capture::Capture;
pub use model::{History, HistoryView, MAX_FILE_BYTES, Origin, Prefs, SCHEMA_VERSION, is_week_key};

use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::RandomState;

use openremote_core::{DecisionId, SessionId};
use serde_json::Value;

use capture::{Call, Signal};
use changes::{Change, count_changes};
use model::{Answer, Decision, Turn};

const STALE_SECS: i64 = 2 * 3600;
const MAX_DRAFTS: usize = 256;
const MAX_REQUESTS: usize = 64;
const MAX_PENDING: usize = 256;
const MAX_FILES_PER_TURN: usize = 4096;

struct Draft {
    number: u64,
    last_event: i64,
    paths: HashSet<u64>,
    pending: VecDeque<(Call, Vec<Change>)>,
    turn: Turn,
}

impl Draft {
    fn staged(&mut self, call: Call, changes: Vec<Change>) {
        if let Some(i) = self.pending.iter().position(|(key, _)| *key == call) {
            self.pending.remove(i);
        }
        if self.pending.len() == MAX_PENDING {
            self.pending.pop_front();
        }
        self.pending.push_back((call, changes));
    }

    fn result(&mut self, call: Call, success: bool, patch: Option<Value>, hash: &RandomState) {
        let Some(i) = self.pending.iter().position(|(key, _)| *key == call) else {
            return;
        };
        let Some((_, preview)) = self.pending.remove(i) else {
            return;
        };
        if !success {
            return;
        }
        let completed = patch.and_then(|value| match value {
            Value::String(s) => serde_json::from_str::<Value>(&s).ok(),
            value => Some(value),
        });
        let changes = match completed {
            Some(v) if v.get("changes").is_some_and(Value::is_array) => count_changes(&v, hash),
            _ => preview,
        };
        for change in changes {
            if self.paths.len() < MAX_FILES_PER_TURN {
                self.paths.insert(change.file);
            }
            self.turn.lines_added = self.turn.lines_added.saturating_add(change.added);
            self.turn.lines_removed = self.turn.lines_removed.saturating_add(change.removed);
        }
    }
}

struct Approval {
    id: DecisionId,
    session: SessionId,
    choices: Vec<(String, String)>,
}

pub struct Recorder {
    history: History,
    drafts: HashMap<SessionId, Draft>,
    requests: VecDeque<Approval>,
    // Used only to count distinct file paths in memory. It never goes on the wire or disk.
    hash: RandomState,
}

impl Recorder {
    pub fn new(history: History) -> Self {
        Self {
            history,
            drafts: HashMap::new(),
            requests: VecDeque::new(),
            hash: RandomState::new(),
        }
    }

    pub fn history(&self) -> &History {
        &self.history
    }

    pub fn prune(&mut self, now: i64) -> bool {
        self.history.prune(now)
    }

    pub fn patch_prefs(&mut self, enabled: Option<bool>, hide_projects: Option<bool>) -> bool {
        let old = self.history.prefs.clone();
        if let Some(enabled) = enabled {
            self.history.prefs.enabled = enabled;
            if !enabled {
                self.discard_drafts();
            }
        }
        if let Some(hide) = hide_projects {
            self.history.prefs.hide_projects = hide;
        }
        self.history.prefs != old
    }

    pub fn mark_shown(&mut self, week: &str) -> bool {
        if !is_week_key(week) || self.history.prefs.last_shown_week == week {
            return false;
        }
        self.history.prefs.last_shown_week = week.to_owned();
        true
    }

    pub fn clear(&mut self) {
        self.discard_drafts();
        self.history.turns.clear();
        self.history.decisions.clear();
    }

    fn discard_drafts(&mut self) {
        self.drafts.clear();
        self.requests.clear();
    }

    fn close(&mut self, session: SessionId, end: Option<i64>) -> bool {
        let Some(Draft {
            mut turn,
            last_event,
            paths,
            ..
        }) = self.drafts.remove(&session)
        else {
            return false;
        };
        self.requests.retain(|r| r.session != session);
        turn.end = end.unwrap_or(last_event).max(last_event);
        turn.files_changed = paths.len() as u32;
        self.history.turns.push(turn);
        true
    }

    pub fn close_stale(&mut self, now: i64) -> bool {
        let cutoff = now.saturating_sub(STALE_SECS);
        let stale: Vec<_> = self
            .drafts
            .iter()
            .filter_map(|(id, draft)| (draft.last_event < cutoff).then_some(*id))
            .collect();
        let dirty = !stale.is_empty();
        for id in stale {
            self.close(id, None);
        }
        dirty
    }

    /// A missed or disabled begin is not a turn. Never construct a partial
    /// turn from a late tool event after clear, re-enable, or a dropped batch.
    pub fn observe(
        &mut self,
        session: SessionId,
        event: Capture,
        origin: impl FnOnce() -> Option<Origin>,
    ) -> bool {
        if !self.history.prefs.enabled {
            return false;
        }
        let at = event.at;
        let mut dirty = self.close_stale(at);
        let open = self.drafts.get(&session).map(|draft| draft.number);
        let turn = match &event.signal {
            Signal::Start(n)
            | Signal::Finish(n)
            | Signal::Question(n)
            | Signal::Approval(n, ..)
            | Signal::Tool { turn: n, .. }
            | Signal::Result { turn: n, .. } => Some(*n),
            _ => None,
        };
        match event.signal {
            Signal::Start(number) => {
                if let Some(open) = open {
                    if open >= number {
                        return dirty;
                    }
                    dirty |= self.close(session, None);
                }
                let Some(Origin { app, project }) = origin() else {
                    return dirty;
                };
                if self.drafts.len() == MAX_DRAFTS {
                    if let Some((&oldest, _)) = self.drafts.iter().min_by_key(|(_, d)| d.last_event)
                    {
                        dirty |= self.close(oldest, None);
                    }
                }
                self.drafts.insert(
                    session,
                    Draft {
                        number,
                        last_event: at,
                        paths: HashSet::new(),
                        pending: VecDeque::new(),
                        turn: Turn {
                            app,
                            project,
                            start: at,
                            ..Turn::default()
                        },
                    },
                );
                return dirty;
            }
            Signal::Stop => return dirty | self.close(session, Some(at)),
            Signal::Finish(n) if Some(n) == open => return dirty | self.close(session, Some(at)),
            _ if turn.is_some() && turn != open => return dirty,
            _ => {}
        }
        let Some(draft) = self.drafts.get_mut(&session) else {
            return dirty;
        };
        draft.last_event = draft.last_event.max(at);
        match event.signal {
            Signal::Tool {
                command,
                call,
                input,
                ..
            } => {
                if command {
                    draft.turn.commands_run = draft.turn.commands_run.saturating_add(1);
                }
                if let (Some(call), Some(input)) = (call, input) {
                    draft.staged(call, count_changes(&input, &self.hash));
                }
            }
            Signal::Result {
                call,
                success,
                completed_patch,
                ..
            } => draft.result(call, success, completed_patch, &self.hash),
            Signal::Question(_) => draft.turn.questions = draft.turn.questions.saturating_add(1),
            Signal::Approval(_, id, choices) => {
                if self.requests.len() == MAX_REQUESTS {
                    self.requests.clear();
                }
                self.requests.push_back(Approval {
                    id,
                    session,
                    choices,
                });
            }
            Signal::Retire(id) => self.requests.retain(|r| r.id != id || r.session != session),
            Signal::Answer(id, choice) => {
                let index = self
                    .requests
                    .iter()
                    .position(|r| r.id == id && r.session == session);
                if let Some(request) = index.and_then(|i| self.requests.remove(i)) {
                    let label_denies = request
                        .choices
                        .iter()
                        .any(|(id, label)| *id == choice && refusal(label));
                    self.history.decisions.push(Decision {
                        app: draft.turn.app.clone(),
                        date: at,
                        decision: if refusal(&choice) || label_denies {
                            Answer::Deny
                        } else {
                            Answer::Allow
                        },
                    });
                    dirty = true;
                }
            }
            _ => {}
        }
        dirty
    }
}

fn refusal(text: &str) -> bool {
    let mut words = String::with_capacity(text.len());
    let mut lower = false;
    for c in text.chars() {
        if !c.is_ascii_alphanumeric() {
            words.push(' ');
        } else {
            if lower && c.is_ascii_uppercase() {
                words.push(' ');
            }
            words.push(c.to_ascii_lowercase());
        }
        lower = c.is_ascii_lowercase();
    }
    words.split_ascii_whitespace().any(|word| {
        matches!(
            word,
            "deny"
                | "denied"
                | "decline"
                | "declined"
                | "reject"
                | "rejected"
                | "refuse"
                | "refused"
                | "cancel"
                | "cancelled"
                | "canceled"
                | "abort"
                | "aborted"
        )
    })
}

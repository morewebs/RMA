//! What a worker says to a lead on another machine. It is written into the
//! worker's own chat, and the copy of that chat brings it to the lead's
//! machine, however long that one was away. There it is handed on like the
//! report of any worker, with the work fetched before it.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use openremote_core::{DeviceId, EventPayload, Session, SessionId};
use serde::{Deserialize, Serialize};

use super::super::{Pending, SHORTENED, lock_recovering, name_of};
use super::Brought;
use super::away::Away;
use crate::supervisor::Supervisor;

/// How long after a turn over there its report may take to come.
const REPORT_WITHIN: Duration = Duration::from_secs(30);
/// How long to wait before each try to fetch a worker's work.
const FETCH_AFTER: [u64; 3] = [0, 3, 10];

/// What a restart must not lose.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Kept {
    /// The last report of each worker that its lead was given.
    pub(super) heard: HashMap<SessionId, u64>,
    /// The workers that were sent, from before each one left.
    pub(super) away: HashMap<SessionId, Away>,
    /// The permission a worker's machine still has to be told of.
    pub(super) follow: HashMap<SessionId, String>,
    /// Workers whose machine still has to hear that they stop, and whether
    /// at once.
    pub(super) stop: HashMap<SessionId, bool>,
    /// Workers whose machine is out of reach.
    pub(super) lost: HashSet<SessionId>,
}

/// What the leads here know of their workers on other machines.
pub(in crate::supervisor::team) struct Told {
    file: PathBuf,
    pub(super) kept: StdMutex<Kept>,
    /// Workers whose turn ended and whose report is still to come.
    due: StdMutex<HashMap<SessionId, Instant>>,
    /// One report of a worker is handed on after the other.
    gates: StdMutex<HashMap<SessionId, Arc<tokio::sync::Mutex<()>>>>,
    /// And its machine is told one thing after the other.
    pub(super) turns: StdMutex<HashMap<SessionId, Arc<tokio::sync::Mutex<()>>>>,
    /// Since when machines with workers are out of reach.
    pub(super) unreached: StdMutex<HashMap<DeviceId, Instant>>,
}

impl Told {
    pub(in crate::supervisor::team) fn open(dir: &Path) -> Self {
        let file = dir.join("far-workers.json");
        let kept = std::fs::read(&file)
            .ok()
            .and_then(|raw| serde_json::from_slice(&raw).ok())
            .unwrap_or_default();
        Self {
            file,
            kept: StdMutex::new(kept),
            due: StdMutex::default(),
            gates: StdMutex::default(),
            turns: StdMutex::default(),
            unreached: StdMutex::default(),
        }
    }

    pub(super) fn change<T>(&self, change: impl FnOnce(&mut Kept) -> T) -> T {
        let mut kept = lock_recovering(&self.kept);
        let result = change(&mut kept);
        let saved = serde_json::to_vec(&*kept)
            .map_err(std::io::Error::other)
            .and_then(|raw| openremote_core::fsx::write_private(&self.file, &raw));
        if let Err(err) = saved {
            eprintln!("team: could not save what leads were told: {err}");
        }
        result
    }

    /// Whether the report of a turn that ended is on its way.
    pub(in crate::supervisor::team) fn is_due(&self, worker: &SessionId) -> bool {
        lock_recovering(&self.due)
            .get(worker)
            .is_some_and(|since| since.elapsed() < REPORT_WITHIN)
    }

    pub(in crate::supervisor::team) fn forget(&self, chat: &SessionId) {
        lock_recovering(&self.due).remove(chat);
        lock_recovering(&self.gates).remove(chat);
        let known = {
            let kept = lock_recovering(&self.kept);
            kept.away.contains_key(chat)
                || kept.heard.contains_key(chat)
                || kept.follow.contains_key(chat)
                || kept.stop.contains_key(chat)
        };
        if known {
            self.change(|kept| {
                kept.away.remove(chat);
                kept.heard.remove(chat);
                kept.follow.remove(chat);
                kept.stop.remove(chat);
                kept.lost.remove(chat);
            });
        }
    }
}

impl Brought {
    /// Where the work is, for the lead to read.
    pub(in crate::supervisor::team) fn line(&self) -> String {
        let at = &self.at;
        let mut line = if self.is_branch {
            format!("Its work is in your repository on branch {at}.")
        } else {
            format!(
                "Its work is in your repository as {at}: the branch it works on is another one here."
            )
        };
        if self.uncommitted {
            line.push_str(" The last commit there holds the changes it had not committed.");
        }
        line
    }
}

/// A report as the lead gets it, with where the work is. One cut short ends
/// with the way to read all of it, and that is the lead's own way, not the
/// worker's.
fn retold(text: &str, work: Option<String>, whole: &str) -> String {
    let cut = text.rfind(SHORTENED);
    let cut = cut.filter(|at| !text[at + 1..].contains('\n'));
    let mut told = text[..cut.unwrap_or(text.len())].to_string();
    if let Some(work) = work {
        told.push_str(&format!("\n\n{work}"));
    }
    if cut.is_some() {
        told.push_str(whole);
    }
    told
}

impl Supervisor {
    /// Hands on what a worker has to say, wherever its lead is.
    pub(in crate::supervisor::team) async fn report_to_lead(
        &self,
        worker: &Session,
        report: Pending,
    ) {
        let Some(link) = &worker.parent else {
            return;
        };
        if !self.led_from_afar(worker) {
            return self.deliver(&link.chat, report).await;
        }
        let said = EventPayload::WorkerReport {
            turn: self.current_turn(&worker.id),
            text: report.text,
            note: report.note,
            message: report.message,
        };
        if let Err(err) = self.emit_all(&worker.id, vec![said]) {
            eprintln!("team: a report of chat {} was not kept: {err}", worker.id);
        }
    }

    /// Whether a chat is a worker of this machine's on another one.
    pub(super) fn led_from_here(&self, worker: &Session) -> bool {
        let me = self.with_store(|s| s.this_device());
        let link = worker.parent.as_ref();
        me.is_some()
            && link.is_some_and(|link| link.device == me)
            && self.runs_elsewhere(worker)
            && self.team.told.is_ours(worker)
    }

    /// The copy of a chat brought something new: a turn that ended, a report.
    pub(crate) fn far_news(&self, id: &SessionId, ended: bool, reported: bool) {
        if !ended && !reported {
            return;
        }
        let worker = self.session(id).ok();
        let Some(worker) = worker.filter(|worker| self.led_from_here(worker)) else {
            return;
        };
        let (Some(this), Some(link)) = (self.this.upgrade(), worker.parent) else {
            return;
        };
        let id = *id;
        if ended {
            let now = Instant::now();
            lock_recovering(&self.team.told.due).insert(id, now);
            let this = Arc::clone(&this);
            tokio::spawn(async move {
                tokio::time::sleep(REPORT_WITHIN).await;
                let mut due = lock_recovering(&this.team.told.due);
                if due.get(&id) == Some(&now) {
                    due.remove(&id);
                    drop(due);
                    this.wake_waits_of(&link.chat);
                }
            });
        }
        if reported {
            tokio::spawn(async move { this.hear(id).await });
        }
    }

    /// Gives a lead here what its worker elsewhere reported since the last
    /// time.
    async fn hear(self: Arc<Self>, id: SessionId) {
        let gate = {
            let mut gates = lock_recovering(&self.team.told.gates);
            Arc::clone(gates.entry(id).or_default())
        };
        let _turn = gate.lock().await;
        let Ok(worker) = self.session(&id) else {
            return;
        };
        let Some(lead) = worker.parent.as_ref().map(|link| link.chat) else {
            return;
        };
        let heard = lock_recovering(&self.team.told.kept)
            .heard
            .get(&id)
            .copied();
        let events = self.with_store(|s| s.events_after(&id, heard).unwrap_or_default());
        let mut reports = Vec::new();
        for event in events {
            if let EventPayload::WorkerReport {
                text,
                note,
                message,
                ..
            } = event.payload
            {
                reports.push((event.seq, text, note, message));
            }
        }
        let last = reports.iter().rposition(|(_, _, note, _)| !note);
        for (at, (seq, text, note, message)) in reports.into_iter().enumerate() {
            let work = if Some(at) == last {
                self.fetched(&worker).await
            } else {
                None
            };
            let report = Pending {
                from: id,
                title: name_of(&worker),
                text: retold(&text, work, &self.whole_report(&id, message)),
                queueable: true,
                note,
                message,
            };
            self.deliver(&lead, report).await;
            self.team.told.change(|kept| kept.heard.insert(id, seq));
            if !note {
                lock_recovering(&self.team.told.due).remove(&id);
            }
        }
    }

    /// Brings a worker's work here, and says where it is or why it is not.
    async fn fetched(&self, worker: &Session) -> Option<String> {
        let mut failed = String::new();
        for wait in FETCH_AFTER {
            tokio::time::sleep(Duration::from_secs(wait)).await;
            match self.bring_work(worker).await {
                Ok(brought) => return brought.map(|brought| brought.line()),
                Err(why) => failed = why,
            }
        }
        let compact = self.team_settings().compact_tools;
        let agent = format!("agent:\"{}\"", worker.id);
        let again = crate::team::how_to_with(compact, "diff", &agent)
            .map(|diff| format!(" {diff} tries again."))
            .unwrap_or_default();
        Some(format!(
            "Its work could not be brought to your repository: {}.{again}",
            failed.trim_end_matches('.')
        ))
    }

    /// Hands on the reports that came just before RMA last closed.
    pub(crate) fn far_catch_up(&self) {
        let Some(this) = self.this.upgrade() else {
            return;
        };
        let sessions = self.sessions();
        let there: HashSet<SessionId> = sessions.iter().map(|s| s.id).collect();
        self.team.told.tidy(|id| there.contains(id));
        for worker in sessions.iter().filter(|s| self.led_from_here(s)) {
            tokio::spawn(Arc::clone(&this).hear(worker.id));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_names_the_leads_own_way_to_read_it() {
        let whole = "\n[Shortened; read it here.]";
        let cut = "Report\n\nDone\n[Shortened; read it there.]";
        assert_eq!(
            retold(cut, Some("On branch x.".into()), whole),
            "Report\n\nDone\n\nOn branch x.\n[Shortened; read it here.]"
        );
        assert_eq!(retold("Report\n\nDone", None, whole), "Report\n\nDone");
        // Words of the worker's own that only look like it.
        let quoted = "Report\n[Shortened; a quote]\nMore";
        assert_eq!(retold(quoted, None, whole), quoted);
    }

    #[test]
    fn a_restart_keeps_what_leads_were_told() {
        let dir = tempfile::tempdir().unwrap();
        let worker = SessionId::new();
        Told::open(dir.path()).change(|kept| {
            kept.heard.insert(worker, 7);
            kept.follow.insert(worker, "bypass".into());
        });
        let told = Told::open(dir.path());
        assert_eq!(lock_recovering(&told.kept).heard.get(&worker), Some(&7));
        told.forget(&worker);
        let told = Told::open(dir.path());
        assert!(lock_recovering(&told.kept).heard.is_empty());
        assert!(lock_recovering(&told.kept).follow.is_empty());
    }

    #[test]
    fn the_lead_is_told_where_the_work_is() {
        let mut brought = Brought {
            at: "rma/w-1".into(),
            is_branch: true,
            uncommitted: false,
        };
        assert_eq!(
            brought.line(),
            "Its work is in your repository on branch rma/w-1."
        );
        brought.uncommitted = true;
        assert!(brought.line().ends_with("had not committed."));
        brought.is_branch = false;
        brought.at = "refs/rma/workers/1".into();
        assert!(brought.line().contains("as refs/rma/workers/1"));
    }
}

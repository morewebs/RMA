//! What a lead does to its worker on another machine. The lead's machine
//! decides whether it may; the worker's machine does it, as it would for a
//! lead of its own.

use std::path::PathBuf;
use std::sync::Arc;

use openremote_core::{DeviceId, Session, SessionId};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::super::{
    CleanError, DiffAsk, Sent, StoppedMember, Tree, known_word, lock_recovering, name_of,
};
use super::{Brought, FarMachines};
use crate::supervisor::Supervisor;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "act", rename_all = "snake_case")]
pub(crate) enum LeadAct {
    Message(Sent),
    Interrupt,
    /// The worker and those under it.
    Stop {
        force: bool,
    },
    /// With no more permission than this, when the user set one for its App.
    Resume {
        permission: Option<String>,
    },
    Diff(DiffAsk),
    Clean {
        force: bool,
    },
    /// The lead was given another permission, and its workers go with it.
    Permission {
        word: String,
    },
}

/// What the machine of a lead asks of the machine its worker runs on.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct AsLead {
    pub lead: SessionId,
    /// The lead's name.
    pub title: String,
    /// Which team tools the lead has, for the ways an answer names.
    pub compact: bool,
    #[serde(flatten)]
    pub act: LeadAct,
}

const NOT_YOURS: &str = "no such agent in your team";

fn done(text: String) -> Value {
    json!({"ok": text})
}

fn refused(why: impl Into<String>) -> Value {
    json!({"error": why.into()})
}

fn answer(result: Result<String, String>) -> Value {
    result.map_or_else(refused, done)
}

fn clean_answer(result: Result<String, CleanError>) -> Value {
    result.map_or_else(
        |why| {
            json!({
                "error": why.message(),
                "code": why.code(),
                "uncommitted": why.uncommitted(),
                "unreachable": why.unreachable(),
                "repositories": why.inside(),
            })
        },
        done,
    )
}

/// What the other machine said, as text.
fn text_of(value: &Value) -> Result<String, String> {
    match (value["ok"].as_str(), value["error"].as_str()) {
        (Some(text), _) => Ok(text.to_string()),
        (None, Some(why)) => Err(why.to_string()),
        _ => Err("It did not answer clearly.".into()),
    }
}

fn cleaned(value: &Value) -> Result<String, CleanError> {
    text_of(value).map_err(|message| {
        if value["code"].as_str() != Some("uncommitted_changes") {
            return CleanError::Refused(message);
        }
        let count = |key: &str| value[key].as_u64().map(|n| n as usize);
        let inside = value["repositories"].as_array().into_iter().flatten();
        CleanError::Unsaved {
            message,
            uncommitted: count("uncommitted"),
            unreachable: count("unreachable").unwrap_or(0),
            inside: inside
                .filter_map(|name| name.as_str().map(String::from))
                .collect(),
        }
    })
}

impl Supervisor {
    /// The machine that `device` started the branch of `member` on.
    fn led_by(&self, member: &Session, device: DeviceId) -> Option<DeviceId> {
        self.with_store(|store| {
            let mut at = member;
            for _ in 0..16 {
                let link = at.parent.as_ref()?;
                if link.device == Some(device) {
                    return at.executor;
                }
                at = store.session(&link.chat).ok()?;
            }
            None
        })
    }

    /// The machine to ask for a worker of this machine's that runs on
    /// another. A worker's worker on a third one is reached through the
    /// machine of its own lead. None: it runs here, or is nobody's here.
    pub(in super::super) fn machine_of(&self, member: &Session) -> Option<DeviceId> {
        let me = self.with_store(|s| s.this_device())?;
        if !self.runs_elsewhere(member) {
            return None;
        }
        self.led_by(member, me)
    }

    /// Whether the lead of a chat is on another machine.
    pub(in super::super) fn led_from_afar(&self, worker: &Session) -> bool {
        let me = self.with_store(|s| s.this_device());
        let lead = worker.parent.as_ref().and_then(|link| link.device);
        lead.is_some() && lead != me
    }

    /// Whether a chat beside another can be sent words from here. A lead on
    /// another machine keeps its workers apart.
    pub(in super::super) fn within_reach(&self, sibling: &Session) -> bool {
        let me = self.with_store(|s| s.this_device());
        let led_here = sibling
            .parent
            .as_ref()
            .is_some_and(|link| link.device.is_none() || link.device == me);
        led_here && (!self.runs_elsewhere(sibling) || self.machine_of(sibling).is_some())
    }

    /// A machine's name, and that it is not there.
    pub(in super::super) fn machine_state(&self, id: &DeviceId) -> String {
        let others = self.others();
        match others.into_iter().find(|machine| machine.id == *id) {
            Some(machine) if machine.online => machine.name,
            Some(machine) => format!("{} (offline)", machine.name),
            None => "another machine".into(),
        }
    }

    async fn act_far(
        &self,
        lead: &SessionId,
        worker: SessionId,
        machine: DeviceId,
        act: LeadAct,
    ) -> Result<Value, String> {
        let far = self.far()?;
        let away = self.others().into_iter().find(|m| m.id == machine);
        if let Some(away) = away.filter(|m| !m.online) {
            return Err(format!("{} is offline.", away.name));
        }
        let ask = AsLead {
            lead: *lead,
            title: self.session(lead).map(|s| name_of(&s)).unwrap_or_default(),
            compact: self.team_settings().compact_tools,
            act,
        };
        let asked = far.act(machine, worker, ask).await;
        asked.map_err(|why| format!("{} did not do it: {why}", self.machine_name(&machine)))
    }

    /// Has the machine of a worker do something for its lead here.
    pub(in super::super) async fn ask_far(
        &self,
        lead: &SessionId,
        worker: &Session,
        machine: DeviceId,
        act: LeadAct,
    ) -> Result<String, String> {
        text_of(&self.act_far(lead, worker.id, machine, act).await?)
    }

    pub(in super::super) async fn clean_far(
        &self,
        lead: &SessionId,
        worker: &Session,
        machine: DeviceId,
        force: bool,
    ) -> Result<String, CleanError> {
        // Its commits are on a branch there, and nothing brings them here once
        // the worktree is gone.
        let brought = self.bring_work(worker).await;
        if let (Err(why), false) = (&brought, force) {
            return Err(CleanError::Refused(format!(
                "\"{}\"'s work could not be brought to this computer, so its worktree was kept: {why}",
                name_of(worker)
            )));
        }
        let act = LeadAct::Clean { force };
        let asked = self.act_far(lead, worker.id, machine, act).await;
        let text = cleaned(&asked.map_err(CleanError::Refused)?)?;
        Ok(match brought {
            Ok(Some(brought)) => format!("{text} {}", brought.line()),
            _ => text,
        })
    }

    pub(in super::super) async fn stop_far(
        &self,
        worker: &Session,
        machine: DeviceId,
        force: bool,
    ) -> StoppedMember {
        let name = name_of(worker);
        let lead = worker.parent.as_ref().map_or(worker.id, |link| link.chat);
        let act = LeadAct::Stop { force };
        match self.ask_far(&lead, worker, machine, act).await {
            // One that a stop of its lead took along a moment ago was
            // stopped all the same.
            Ok(_) => StoppedMember::stopped(worker.id, name),
            Err(why) => StoppedMember::failed(worker.id, name, why),
        }
    }

    /// The commits and changes of a worker on another machine, brought into
    /// the repository its lead works in.
    pub(in super::super) async fn bring_work(
        &self,
        worker: &Session,
    ) -> Result<Option<Brought>, String> {
        match self.far_work_of(worker) {
            Some((far, folder)) => far.fetch(worker.clone(), folder).await,
            None => Ok(None),
        }
    }

    /// Where the work of a worker on another machine comes to: the folder of
    /// its lead here.
    pub(in super::super) fn far_work_of(
        &self,
        worker: &Session,
    ) -> Option<(Arc<dyn FarMachines>, PathBuf)> {
        let me = self.with_store(|s| s.this_device())?;
        let link = worker.parent.as_ref()?;
        if link.device != Some(me) || link.worktree_branch.is_none() {
            return None;
        }
        let folder = self.session(&link.chat).ok()?.workspace?;
        Some((Arc::clone(self.far().ok()?), folder))
    }

    /// Gives a worker's machine the permission its lead has now. One that is
    /// away gets it once it is back.
    pub(in super::super) fn follow_far(&self, worker: &Session, word: String) {
        let Some(this) = self.this.upgrade() else {
            return;
        };
        self.team.told.follow(worker.id, word);
        let worker = worker.id;
        tokio::spawn(async move { this.lead_far(worker).await });
    }

    pub(super) async fn lead_far(self: Arc<Self>, worker: SessionId) {
        let mut pause = 5;
        while let Some(word) = self.team.told.to_follow(&worker) {
            let found = self.session(&worker).ok();
            let reached = found.and_then(|w| Some((self.machine_of(&w)?, w.parent?.chat)));
            let Some((machine, lead)) = reached else {
                return self.team.told.followed(&worker, &word);
            };
            let act = LeadAct::Permission { word: word.clone() };
            if self.act_far(&lead, worker, machine, act).await.is_ok() {
                self.team.told.followed(&worker, &word);
                continue;
            }
            tokio::time::sleep(std::time::Duration::from_secs(pause)).await;
            pause = (pause * 2).min(120);
        }
    }

    /// Does what the lead of a worker asks from another machine, `peer`.
    pub(crate) async fn as_lead(
        self: &Arc<Self>,
        peer: DeviceId,
        worker: &SessionId,
        ask: AsLead,
    ) -> Value {
        let target = self.session(worker).ok();
        let Some(target) = target.filter(|t| self.led_by(t, peer).is_some()) else {
            return refused(NOT_YOURS);
        };
        if let Some(machine) = self.machine_of(&target) {
            let far = match self.far() {
                Ok(far) => Arc::clone(far),
                Err(why) => return refused(why),
            };
            let asked = far.act(machine, target.id, ask).await;
            return asked.unwrap_or_else(|why| {
                refused(format!(
                    "{} did not do it: {why}",
                    self.machine_name(&machine)
                ))
            });
        }
        if self.runs_elsewhere(&target) {
            return refused(NOT_YOURS);
        }
        match ask.act {
            LeadAct::Message(sent) => {
                let from = (ask.lead, ask.title);
                answer(self.message_member(from, target, sent, ask.compact).await)
            }
            LeadAct::Interrupt => answer(self.interrupt_member(&target).await),
            LeadAct::Stop { force } => {
                if force {
                    self.force_stop_branch(&target.id, true).await;
                    self.auto_clean_soon(&target.id);
                    return done(String::new());
                }
                let stop = self.stop_tree(&target.id, true).await;
                self.auto_clean_soon(&target.id);
                let left = stop.members.into_iter().find_map(|m| m.reason);
                left.map_or_else(|| done(String::new()), refused)
            }
            LeadAct::Resume { permission } => {
                answer(self.resume_member(&target, permission, ask.compact).await)
            }
            LeadAct::Diff(diff) => answer(self.diff_member(&ask.lead, &target, diff).await),
            LeadAct::Clean { force } => clean_answer(self.clean_member(&target, force).await),
            LeadAct::Permission { word } => {
                let apps = self.harnesses();
                let app = apps.iter().find(|app| app.id == target.harness);
                if let Some(word) = app.and_then(|app| known_word(app, &word)) {
                    self.follow_member(&target.id, word).await;
                }
                done(String::new())
            }
        }
    }

    /// Stops what still runs of a branch at once, wherever it runs.
    pub(in super::super) async fn force_stop_branch(&self, id: &SessionId, include_self: bool) {
        self.note_branch_stop(id);
        // Only what still runs or starts, all at once: a worker that ended
        // long ago has nothing left to stop.
        let tree = Tree::new(self.sessions());
        let itself = tree.get(id).filter(|_| include_self);
        let running = itself.into_iter().chain(tree.descendants(id));
        let running = running.filter(|member| member.status.is_alive());
        futures_util::future::join_all(running.map(|member| async move {
            match self.machine_of(member) {
                Some(machine) => {
                    self.stop_far(member, machine, true).await;
                }
                None => {
                    let _ = self.force_stop_only(&member.id).await;
                }
            }
        }))
        .await;
    }
}

impl super::reports::Told {
    fn follow(&self, worker: SessionId, word: String) {
        self.change(|kept| kept.follow.insert(worker, word));
    }

    fn to_follow(&self, worker: &SessionId) -> Option<String> {
        lock_recovering(&self.kept).follow.get(worker).cloned()
    }

    /// Unless another word came meanwhile.
    fn followed(&self, worker: &SessionId, word: &str) {
        self.change(|kept| {
            if kept.follow.get(worker).is_some_and(|now| now == word) {
                kept.follow.remove(worker);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_lead_asks_survives_the_way() {
        let lead = SessionId::new();
        let asks = [
            LeadAct::Message(Sent {
                text: "Go on".into(),
                steer: true,
                release: false,
                own: true,
            }),
            LeadAct::Interrupt,
            LeadAct::Stop { force: true },
            LeadAct::Resume { permission: None },
            LeadAct::Diff(DiffAsk {
                page: Some(2),
                ..DiffAsk::default()
            }),
            LeadAct::Clean { force: false },
            LeadAct::Permission {
                word: "bypass".into(),
            },
        ];
        for act in asks {
            let ask = AsLead {
                lead,
                title: "Lead".into(),
                compact: true,
                act,
            };
            let sent = serde_json::to_value(&ask).unwrap();
            let read: AsLead = serde_json::from_value(sent.clone()).unwrap();
            assert_eq!(serde_json::to_value(&read).unwrap(), sent);
            assert_eq!(read.lead, lead);
        }
    }

    #[test]
    fn a_refused_clean_says_there_what_it_says_here() {
        let unsaved = CleanError::Unsaved {
            message: "2 uncommitted changes".into(),
            uncommitted: Some(2),
            unreachable: 1,
            inside: vec!["vendor/lib".into()],
        };
        let there = cleaned(&clean_answer(Err(unsaved))).unwrap_err();
        assert_eq!(there.message(), "2 uncommitted changes");
        assert_eq!(there.code(), Some("uncommitted_changes"));
        assert_eq!(there.uncommitted(), Some(2));
        assert_eq!(there.unreachable(), Some(1));
        assert_eq!(there.inside(), ["vendor/lib".to_string()]);

        let refused = cleaned(&clean_answer(Err(CleanError::Refused("No".into())))).unwrap_err();
        assert_eq!((refused.message(), refused.code()), ("No", None));
        assert_eq!(cleaned(&done("Gone".into())).unwrap(), "Gone");
        assert!(cleaned(&Value::Null).is_err());
    }
}

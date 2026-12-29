//! The workers this machine sent to others, written down. Only these speak to
//! a lead here. What their machine could not be told is told once it can be
//! reached, and a lead does not wait for one that stays out of reach.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use openremote_core::{DeviceId, Session, SessionId, SessionStatus, now_ms};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::super::{Pending, StoppedMember, lock_recovering, name_of};
use super::acts::{AsLead, LeadAct, NOT_YOURS, text_of};
use super::reports::Told;
use crate::supervisor::Supervisor;

/// A worker that was sent and is not there after this long is not coming.
const MAY_LAND: i64 = 15 * 60 * 1000;
/// How long one that nobody ever saw is remembered.
const FORGOTTEN: i64 = 7 * 24 * 60 * 60 * 1000;
/// How long a machine is out of reach before its workers' leads go on
/// without them.
const LOST_AFTER: Duration = Duration::from_secs(5 * 60);

/// A worker on another machine, as this one sent it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Away {
    pub machine: DeviceId,
    pub lead: SessionId,
    pub app: String,
    pub start_id: Option<String>,
    pub at: i64,
}

/// What a worker's machine still has to be told.
#[derive(Clone, Debug, PartialEq)]
enum Errand {
    Stop { force: bool },
    Follow { word: String },
}

impl Told {
    pub(super) fn sent(&self, worker: SessionId, away: Away) {
        self.change(|kept| kept.away.insert(worker, away));
    }

    /// The id an earlier try of the same start gave its worker, which may
    /// have arrived without a word of it. One that was called off is none.
    pub(super) fn sent_before(
        &self,
        lead: &SessionId,
        machine: DeviceId,
        start_id: Option<&str>,
    ) -> Option<SessionId> {
        let start_id = start_id?;
        let kept = lock_recovering(&self.kept);
        let mut sent = kept.away.iter().filter(|(worker, away)| {
            away.lead == *lead
                && away.machine == machine
                && away.start_id.as_deref() == Some(start_id)
                && !kept.stop.contains_key(worker)
        });
        sent.next().map(|(worker, _)| *worker)
    }

    /// Whether a chat is a worker this machine sent to where it runs. Any
    /// device of the account can write a lead into a chat of its own.
    pub(super) fn is_ours(&self, worker: &Session) -> bool {
        let kept = lock_recovering(&self.kept);
        let lead = worker.parent.as_ref().map(|link| link.chat);
        kept.away
            .get(&worker.id)
            .is_some_and(|away| Some(away.machine) == worker.executor && Some(away.lead) == lead)
    }

    /// Workers of these leads whose chat did not get here yet, and their App.
    pub(in crate::supervisor::team) fn unseen_from(
        &self,
        leads: &[SessionId],
        seen: impl Fn(&SessionId) -> bool,
    ) -> Vec<(SessionId, String)> {
        let kept = lock_recovering(&self.kept);
        let sent = kept.away.iter();
        sent.filter(|(worker, away)| leads.contains(&away.lead) && !seen(worker))
            .map(|(worker, away)| (*worker, away.app.clone()))
            .collect()
    }

    /// Whether a lead goes on without this worker: it was told to stop, or
    /// its machine is out of reach.
    pub(in crate::supervisor::team) fn is_out(&self, worker: &SessionId) -> bool {
        let kept = lock_recovering(&self.kept);
        kept.lost.contains(worker) || kept.stop.contains_key(worker)
    }

    pub(super) fn follow(&self, worker: SessionId, word: String) {
        self.change(|kept| kept.follow.insert(worker, word));
    }

    fn stop(&self, worker: SessionId, force: bool) {
        self.change(|kept| *kept.stop.entry(worker).or_default() |= force);
    }

    fn stops(&self, worker: &SessionId) -> bool {
        lock_recovering(&self.kept).stop.contains_key(worker)
    }

    /// Takes back a stop its machine has not heard of. False: there is none.
    pub(in crate::supervisor::team) fn call_off_stop(&self, worker: &SessionId) -> bool {
        self.stops(worker) && self.change(|kept| kept.stop.remove(worker).is_some())
    }

    /// The next thing to tell. A stop does not wait for anything else.
    fn errand(&self, worker: &SessionId) -> Option<Errand> {
        let kept = lock_recovering(&self.kept);
        let stop = kept.stop.get(worker);
        let stop = stop.map(|force| Errand::Stop { force: *force });
        stop.or_else(|| {
            let word = kept.follow.get(worker)?.clone();
            Some(Errand::Follow { word })
        })
    }

    /// Unless something else is to be told by now.
    fn done(&self, worker: &SessionId, errand: &Errand) {
        self.change(|kept| match errand {
            Errand::Stop { force } if kept.stop.get(worker) == Some(force) => {
                kept.stop.remove(worker);
            }
            Errand::Follow { word } if kept.follow.get(worker) == Some(word) => {
                kept.follow.remove(worker);
            }
            _ => {}
        });
    }

    fn with_errands(&self) -> HashSet<SessionId> {
        let kept = lock_recovering(&self.kept);
        kept.stop
            .keys()
            .chain(kept.follow.keys())
            .copied()
            .collect()
    }

    /// One at a time tells a worker's machine something, so the last word is
    /// the one that counts there.
    fn turn_of(&self, worker: &SessionId) -> Arc<tokio::sync::Mutex<()>> {
        let mut turns = lock_recovering(&self.turns);
        turns.retain(|_, turn| Arc::strong_count(turn) > 1);
        Arc::clone(turns.entry(*worker).or_default())
    }

    /// Lets go of what is kept about chats that are gone.
    pub(super) fn tidy(&self, there: impl Fn(&SessionId) -> bool) {
        let oldest = now_ms() - FORGOTTEN;
        self.change(|kept| {
            kept.away.retain(|id, away| there(id) || away.at > oldest);
            let away: HashSet<SessionId> = kept.away.keys().copied().collect();
            let known = |id: &SessionId| there(id) || away.contains(id);
            kept.heard.retain(|id, _| known(id));
            kept.follow.retain(|id, _| known(id));
            kept.stop.retain(|id, _| known(id));
            kept.lost.retain(known);
        });
    }
}

impl Supervisor {
    /// The machine a worker was sent to and the lead it has here, whether or
    /// not its chat got here.
    fn reach(&self, worker: &SessionId) -> Option<(DeviceId, SessionId)> {
        let away = lock_recovering(&self.team.told.kept)
            .away
            .get(worker)
            .map(|away| (away.machine, away.lead));
        away.or_else(|| {
            let chat = self.session(worker).ok()?;
            Some((self.machine_of(&chat)?, chat.parent?.chat))
        })
    }

    /// Whether a worker its machine does not know may still arrive there.
    fn may_land(&self, worker: &SessionId) -> bool {
        let kept = lock_recovering(&self.team.told.kept);
        let sent = kept.away.get(worker).map(|away| away.at);
        drop(kept);
        sent.is_some_and(|at| now_ms() - at < MAY_LAND) && self.session(worker).is_err()
    }

    /// Asks a machine for something, as the lead of a worker there.
    pub(super) async fn tell(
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

    /// Tells a worker's machine what it was not told yet. The error says why
    /// it could not be, or why the worker did not stop.
    pub(super) async fn settle(&self, worker: &SessionId) -> Result<(), String> {
        if self.team.told.errand(worker).is_none() {
            return Ok(());
        }
        let turn = self.team.told.turn_of(worker);
        let _turn = turn.lock().await;
        self.run_errands(worker).await
    }

    async fn run_errands(&self, worker: &SessionId) -> Result<(), String> {
        while let Some(errand) = self.team.told.errand(worker) {
            let Some((machine, lead)) = self.reach(worker) else {
                self.team.told.done(worker, &errand);
                continue;
            };
            let act = match &errand {
                Errand::Stop { force } => LeadAct::Stop { force: *force },
                Errand::Follow { word } => LeadAct::Permission { word: word.clone() },
            };
            let said = self.tell(&lead, *worker, machine, act).await?;
            let unknown = said["error"].as_str() == Some(NOT_YOURS);
            if unknown && self.may_land(worker) {
                let name = self.machine_name(&machine);
                return Err(format!("It is still on its way to {name}."));
            }
            self.team.told.done(worker, &errand);
            if !unknown && matches!(errand, Errand::Stop { .. }) {
                text_of(&said)?;
            }
        }
        Ok(())
    }

    /// Stops a worker that was sent, now or as soon as its machine hears it.
    pub(super) async fn stop_there(&self, worker: &SessionId, force: bool) -> Result<(), String> {
        self.team.told.stop(*worker, force);
        let stopped = self.settle(worker).await;
        stopped.map_err(|why| {
            if self.team.told.stops(worker) {
                format!("{why} RMA stops it as soon as it can.")
            } else {
                why
            }
        })
    }

    pub(in super::super) async fn stop_far(&self, worker: &Session, force: bool) -> StoppedMember {
        let name = name_of(worker);
        match self.stop_there(&worker.id, force).await {
            // One that a stop of its lead took along a moment ago was
            // stopped all the same.
            Ok(()) => StoppedMember::stopped(worker.id, name),
            Err(why) => StoppedMember::failed(worker.id, name, why),
        }
    }

    /// Gives a worker's machine the permission its lead has now. One that is
    /// away gets it once it is back.
    pub(in super::super) fn follow_far(&self, worker: SessionId, word: String) {
        self.team.told.follow(worker, word);
        if let Some(this) = self.this.upgrade() {
            tokio::spawn(async move { this.settle(&worker).await });
        }
    }

    /// Looks after the workers elsewhere, every now and then.
    pub(crate) async fn far_beat(&self) {
        self.look_after(LOST_AFTER).await;
    }

    pub(super) async fn look_after(&self, lost_after: Duration) {
        let machines = self.others().into_iter();
        let online: HashSet<DeviceId> = machines.filter(|m| m.online).map(|m| m.id).collect();
        for worker in self.team.told.with_errands() {
            let reached = self.reach(&worker);
            if reached.is_some_and(|(machine, _)| !online.contains(&machine)) {
                continue;
            }
            let turn = self.team.told.turn_of(&worker);
            if let (Some(this), Ok(turn)) = (self.this.upgrade(), turn.try_lock_owned()) {
                tokio::spawn(async move {
                    let _turn = turn;
                    this.run_errands(&worker).await
                });
            }
        }

        let workers = self.sessions().into_iter();
        let workers: Vec<Session> = workers
            .filter(|w| w.status.is_alive() && self.led_from_here(w))
            .collect();
        let gone: HashSet<DeviceId> = {
            let mut unreached = lock_recovering(&self.team.told.unreached);
            unreached.retain(|machine, _| !online.contains(machine));
            for machine in workers.iter().filter_map(|w| w.executor) {
                if !online.contains(&machine) {
                    unreached.entry(machine).or_insert_with(Instant::now);
                }
            }
            let long = unreached
                .iter()
                .filter(|(_, at)| at.elapsed() >= lost_after);
            long.map(|(machine, _)| *machine).collect()
        };
        let before = lock_recovering(&self.team.told.kept).lost.clone();
        // One that was out of reach before a restart still is, until its
        // machine is back.
        let lost: HashSet<SessionId> = workers
            .iter()
            .filter(|w| {
                w.executor.is_some_and(|machine| {
                    gone.contains(&machine)
                        || (before.contains(&w.id) && !online.contains(&machine))
                })
            })
            .map(|w| w.id)
            .collect();
        if lost == before {
            return;
        }
        self.team.told.change(|kept| kept.lost.clone_from(&lost));
        for worker in workers {
            let Some(lead) = worker.parent.as_ref().map(|link| link.chat) else {
                continue;
            };
            let (is, was) = (lost.contains(&worker.id), before.contains(&worker.id));
            let at_work = matches!(
                worker.status,
                SessionStatus::Starting | SessionStatus::Working | SessionStatus::Waiting
            ) && !self.awaits_words(&worker);
            if is && !was && at_work && !self.team.told.stops(&worker.id) {
                self.deliver(&lead, self.lost_report(&worker)).await;
            }
            if is != was {
                self.wake_waits_of(&lead);
            }
        }
    }

    /// What a lead hears of a worker whose machine went away.
    fn lost_report(&self, worker: &Session) -> Pending {
        let title = name_of(worker);
        let machine = worker.executor.map(|machine| self.machine_name(&machine));
        Pending {
            from: worker.id,
            text: format!(
                "Your worker \"{title}\" ({}, id {}) was at work when RMA lost touch with {}. It may still be working there, and its report comes once that machine is back. Until then it is not waited for and does not count against the limits. Go on without it, or do its work another way if it cannot wait.",
                self.harness_name(&worker.harness),
                worker.id,
                machine.unwrap_or_else(|| "its machine".into()),
            ),
            title,
            queueable: true,
            // Its report takes the place of this.
            note: true,
            message: None,
        }
    }
}

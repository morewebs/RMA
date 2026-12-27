//! What happens when an App's plan limit stops a chat.
//!
//! The supervisor notices the limit and keeps it on the chat
//! (`Session::limit`). From there one of these goes first, in this order: a
//! limit rule (a request, a wait, then a message), the switch to another App
//! the user chose for all limits of this one, or nothing: the chat says so and
//! offers what can be done.
//!
//! RMA never goes from one account of an App to another by itself.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;

use openremote_core::{LimitNext, Session, SessionId, now_ms};
use serde::{Deserialize, Serialize};

use crate::features::FeatureContext;
use crate::supervisor::{Supervisor, TaskState, lock_recovering};

pub(crate) mod request;
pub(crate) mod words;

pub(crate) const ID: &str = "limits";
const FILE: &str = "limits.json";
/// What `data_changed` calls a change of the rules or the switches.
const CHANGED: &str = "limits";
pub(crate) const GO_ON: &str = "continue";
/// Rules stop after so many tries without a completed turn.
const TRIES: u32 = 3;
const RUNS_KEPT: usize = 20;
/// Clocks differ, and a plan is not full again on the very second.
const AFTER_RESET: i64 = 10_000;
const LOOK: i64 = 30_000;

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum LimitRunState {
    /// The request was sent, and the wait is not over.
    Waiting,
    Continued,
    /// The user went on or stopped, or the App did by itself.
    Dropped,
    Failed,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub(crate) struct LimitRun {
    pub at: i64,
    pub chat: SessionId,
    pub state: LimitRunState,
    /// What the address answered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// "When this App hits a limit, send a request, wait, and go on."
#[derive(Clone, Serialize, Deserialize, Debug)]
pub(crate) struct LimitRule {
    pub id: String,
    pub name: String,
    pub harness: String,
    /// Only chats in this folder. None: every chat of the App.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<PathBuf>,
    pub method: String,
    pub url: String,
    /// The headers' names. Their values are secrets, and stay on this computer.
    #[serde(default)]
    pub headers: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    pub wait_seconds: u32,
    pub text: String,
    pub enabled: bool,
    /// Saved from another device, which does not learn of the chats that are
    /// only on this computer: it leaves them alone.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub from_peer: bool,
    /// Newest first.
    #[serde(default)]
    pub runs: Vec<LimitRun>,
    pub created_at: i64,
    pub updated_at: i64,
}

impl LimitRule {
    fn is_for(&self, session: &Session) -> bool {
        self.enabled
            && self.harness == session.harness
            && (!self.from_peer || session.executor.is_some())
            && match (&self.workspace, &session.workspace) {
                (None, _) => true,
                (Some(folder), Some(chat)) => chat.starts_with(folder),
                (Some(_), None) => false,
            }
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub(crate) struct Saved {
    #[serde(default)]
    pub rules: Vec<LimitRule>,
    /// App to App: what "always do this" was chosen for.
    #[serde(default)]
    pub switches: BTreeMap<String, String>,
    /// The switches chosen on another device. Like its rules, they leave the
    /// chats alone that are only on this computer.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub switches_from_peers: BTreeSet<String>,
}

impl Saved {
    /// The App the user chose for every limit of this chat's App.
    fn switch_for(&self, session: &Session) -> Option<String> {
        let app = &session.harness;
        if self.switches_from_peers.contains(app) && session.executor.is_none() {
            return None;
        }
        self.switches.get(app).cloned()
    }
}

/// What RMA has done by itself in one chat since its user last acted.
#[derive(Default)]
struct Auto {
    /// Moves when the user acts, so that what was under way finds out.
    acted: u64,
    tries: u32,
    moved: bool,
    /// The turn, and how often its model answered with a limit since it last
    /// said something.
    retries: (u64, u32),
    /// The turn is still open, and the App tries again by itself.
    waiting: bool,
}

pub(crate) struct Limits {
    ctx: FeatureContext,
    supervisor: Weak<Supervisor>,
    saved: Mutex<Saved>,
    chats: Mutex<HashMap<SessionId, Auto>>,
    /// One at a time goes on with a chat.
    places: Mutex<HashMap<SessionId, Arc<tokio::sync::Mutex<()>>>>,
    /// The turns RMA ends to go on, and whether they have ended.
    ending: Mutex<HashMap<SessionId, (u64, bool)>>,
    look_now: tokio::sync::Notify,
    running: OnceLock<tokio::task::AbortHandle>,
}

impl Drop for Limits {
    fn drop(&mut self) {
        if let Some(running) = self.running.get() {
            running.abort();
        }
    }
}

/// While it lives, the end of the chat's turn is no news: RMA goes on.
pub(crate) struct Ending<'a>(&'a Limits, SessionId);

impl Ending<'_> {
    pub(crate) fn turn_ended(&self) -> bool {
        let ending = lock_recovering(&self.0.ending);
        ending.get(&self.1).is_some_and(|(_, ended)| *ended)
    }
}

impl Drop for Ending<'_> {
    fn drop(&mut self) {
        lock_recovering(&self.0.ending).remove(&self.1);
    }
}

impl Limits {
    pub(crate) fn new(ctx: FeatureContext, supervisor: Weak<Supervisor>) -> Self {
        let saved: Saved = match ctx.read(FILE) {
            Ok(Some(raw)) => serde_json::from_slice(&raw).unwrap_or_else(|e| {
                eprintln!("warning: the limit rules cannot be read: {e}");
                Saved::default()
            }),
            Ok(None) => Saved::default(),
            Err(e) => {
                eprintln!("warning: the limit rules cannot be read: {e}");
                Saved::default()
            }
        };
        Self {
            ctx,
            supervisor,
            saved: Mutex::new(saved),
            chats: Mutex::default(),
            places: Mutex::default(),
            ending: Mutex::default(),
            look_now: tokio::sync::Notify::new(),
            running: OnceLock::new(),
        }
    }

    pub(crate) fn start(self: &Arc<Self>) {
        let limits = Arc::downgrade(self);
        let task = tokio::spawn(async move {
            loop {
                let Some(this) = limits.upgrade() else { return };
                let wait = this.look();
                let nudged = this.look_now.notified();
                tokio::select! {
                    () = tokio::time::sleep(wait) => {}
                    () = nudged => {}
                }
            }
        });
        let _ = self.running.set(task.abort_handle());
    }

    /// Goes on with every chat whose time has come. Answers how long until
    /// the next one.
    fn look(self: &Arc<Self>) -> Duration {
        let up = self.supervisor.upgrade();
        // What is due while RMA closes is done when it is back.
        let Some(supervisor) = up.filter(|supervisor| !supervisor.is_leaving()) else {
            return Duration::from_millis(LOOK as u64);
        };
        let now = now_ms();
        let mut wait = LOOK;
        for (chat, next) in supervisor.limits_waiting() {
            if next.at > now {
                wait = wait.min(next.at - now);
                continue;
            }
            // Read first: whoever acts from here on comes first.
            let acted = self.acted(&chat);
            if let Some(next) = supervisor.take_limit_next(&chat) {
                let this = Arc::clone(self);
                tokio::spawn(async move { this.time_is_up(chat, next, acted).await });
            }
        }
        Duration::from_millis(wait.max(20) as u64)
    }

    fn auto<T>(&self, chat: &SessionId, change: impl FnOnce(&mut Auto) -> T) -> T {
        change(lock_recovering(&self.chats).entry(*chat).or_default())
    }

    /// Another number than before: the user has acted since.
    pub(crate) fn acted(&self, chat: &SessionId) -> u64 {
        self.auto(chat, |auto| auto.acted)
    }

    pub(crate) fn place_of(&self, chat: &SessionId) -> Arc<tokio::sync::Mutex<()>> {
        Arc::clone(lock_recovering(&self.places).entry(*chat).or_default())
    }

    pub(crate) fn ending(&self, chat: &SessionId, turn: u64) -> Ending<'_> {
        lock_recovering(&self.ending).insert(*chat, (turn, false));
        Ending(self, *chat)
    }

    /// The chat's turn was cut short. Whether RMA did that to go on.
    pub(crate) fn ends_turn(&self, chat: &SessionId, turn: u64) -> bool {
        match lock_recovering(&self.ending).get_mut(chat) {
            Some((ours, ended)) if *ours == turn => {
                *ended = true;
                true
            }
            _ => false,
        }
    }

    // ---- what the supervisor says ----

    /// The user wrote to the chat, stopped it, or chose how it goes on. That
    /// ends what RMA was about to do. Answers what [`Self::acted`] is now.
    pub(crate) fn user_acted(&self, chat: &SessionId) -> u64 {
        self.auto(chat, |auto| {
            *auto = Auto {
                acted: auto.acted + 1,
                retries: auto.retries,
                waiting: auto.waiting,
                ..Auto::default()
            };
            auto.acted
        })
    }

    /// A turn completed.
    pub(crate) fn all_good(&self, chat: &SessionId) {
        if let Some(auto) = lock_recovering(&self.chats).get_mut(chat) {
            auto.tries = 0;
            auto.waiting = false;
        }
    }

    /// The model answered with a limit and is asked again in the same turn.
    /// How often that was.
    pub(crate) fn tried_again(&self, chat: &SessionId, turn: u64) -> u32 {
        self.auto(chat, |auto| {
            if auto.retries.0 != turn {
                auto.retries = (turn, 0);
            }
            auto.retries.1 += 1;
            auto.retries.1
        })
    }

    pub(crate) fn waits_in_turn(&self, chat: &SessionId) {
        self.auto(chat, |auto| auto.waiting = true);
    }

    /// The model speaks again: whether a limit it waited for is over with that.
    pub(crate) fn speaks(&self, chat: &SessionId) -> bool {
        lock_recovering(&self.chats)
            .get_mut(chat)
            .is_some_and(|auto| {
                auto.retries.1 = 0;
                std::mem::take(&mut auto.waiting)
            })
    }

    /// A limit stopped the chat.
    pub(crate) fn hit(self: &Arc<Self>, chat: SessionId) {
        let this = Arc::clone(self);
        tokio::spawn(async move { this.answer(chat).await });
    }

    async fn answer(self: Arc<Self>, chat: SessionId) {
        let Some(supervisor) = self.supervisor.upgrade() else {
            return;
        };
        let Ok(session) = supervisor.session(&chat) else {
            return;
        };
        // Bots have their own way to try again.
        if session.bot_id.is_some() {
            return;
        }
        let (rule, target) = {
            let saved = lock_recovering(&self.saved);
            let rule = saved.rules.iter().find(|rule| rule.is_for(&session));
            (rule.cloned(), saved.switch_for(&session))
        };
        if let Some(rule) = rule {
            return self.follow_rule(&supervisor, chat, rule).await;
        }
        // A worker answers to its lead, which chose its App. An endpoint of
        // the user's own has limits of its own.
        let its_own = session.parent.is_none() && session.endpoint_id.is_none();
        if let Some(target) = target.filter(|_| its_own) {
            self.always_switch(&supervisor, &session, &target).await;
        }
    }

    // ---- a rule ----

    async fn follow_rule(&self, supervisor: &Arc<Supervisor>, chat: SessionId, rule: LimitRule) {
        let app = supervisor.app_name(&rule.harness);
        let (tries, acted) = self.auto(&chat, |auto| {
            auto.tries += 1;
            (auto.tries, auto.acted)
        });
        if tries > TRIES {
            let text = format!(
                "{app}'s limit is still reached after {TRIES} tries of the automation '{}'. It does not try again until you go on.",
                rule.name
            );
            let _ = supervisor.append_note(&chat, text);
            return;
        }
        let at = now_ms();
        let answer = request::send(&rule, self.header_values(&rule.id)).await;
        let run = |state, status, error| LimitRun {
            at,
            chat,
            state,
            status,
            error,
        };
        let host = request::host_of(&rule.url);
        let status = match answer {
            Ok(status) if (200..300).contains(&status) => status,
            other => {
                let (status, why) = match other {
                    Ok(status) => (Some(status), format!("it answered {status}")),
                    Err(why) => (None, why),
                };
                let text = format!(
                    "{app}'s limit is reached. The automation '{}' sent its request to {host}, but {why}. RMA did not continue this chat.",
                    rule.name
                );
                self.note_run(&rule.id, run(LimitRunState::Failed, status, Some(why)));
                let _ = supervisor.append_note(&chat, text);
                return;
            }
        };
        let next = LimitNext {
            at: now_ms() + i64::from(rule.wait_seconds) * 1000,
            text: rule.text.clone(),
            rule: Some(rule.id.clone()),
        };
        let untouched = self.acted(&chat) == acted && self.is_on(&rule.id);
        if !untouched || !supervisor.set_limit_next(&chat, Some(next)) {
            self.note_run(&rule.id, run(LimitRunState::Dropped, Some(status), None));
            return;
        }
        self.note_run(&rule.id, run(LimitRunState::Waiting, Some(status), None));
        let _ = supervisor.append_note(
            &chat,
            format!(
                "{app}'s limit is reached. The automation '{}' sent its request to {host} and goes on in {}.",
                rule.name,
                in_words(rule.wait_seconds)
            ),
        );
        self.look_now.notify_one();
    }

    /// The wait before a message is over, or the limit has reset.
    async fn time_is_up(self: Arc<Self>, chat: SessionId, next: LimitNext, acted: u64) {
        let Some(supervisor) = self.supervisor.upgrade() else {
            return;
        };
        if next.rule.as_ref().is_some_and(|rule| !self.is_on(rule)) {
            return self.dropped(&chat, &next);
        }
        if next.rule.is_none() {
            if let Some(later) = supervisor.limit_still_there(&chat).await {
                if self.acted(&chat) == acted {
                    let at = later + AFTER_RESET;
                    supervisor.set_limit_next(&chat, Some(LimitNext { at, ..next }));
                }
                return;
            }
        }
        let went = supervisor.go_on(&chat, &next.text, None, acted).await;
        if let Ok(false) = went {
            // The user did something else in the meantime.
            return self.dropped(&chat, &next);
        }
        if let Err(why) = &went {
            let _ =
                supervisor.append_note(&chat, format!("RMA could not continue this chat: {why}"));
        }
        if let Some(rule) = &next.rule {
            self.end_run(rule, &chat, went.err().map(|why| why.to_string()));
        }
    }

    /// The user went on, so a rule that waited has nothing left to do.
    pub(crate) fn dropped(&self, chat: &SessionId, next: &LimitNext) {
        if let Some(rule) = &next.rule {
            self.change_run(rule, chat, |run| run.state = LimitRunState::Dropped);
        }
    }

    fn is_on(&self, rule: &str) -> bool {
        let saved = lock_recovering(&self.saved);
        saved.rules.iter().any(|r| r.id == rule && r.enabled)
    }

    /// The rule was turned off or removed: the chats that wait for it stay as
    /// they are.
    pub(crate) fn forget_waits(&self, rule: &str) {
        let Some(supervisor) = self.supervisor.upgrade() else {
            return;
        };
        for (chat, next) in supervisor.limits_waiting() {
            if next.rule.as_deref() == Some(rule) {
                supervisor.set_limit_next(&chat, None);
            }
        }
    }

    fn end_run(&self, rule: &str, chat: &SessionId, error: Option<String>) {
        self.change_run(rule, chat, |run| {
            run.state = match error {
                Some(_) => LimitRunState::Failed,
                None => LimitRunState::Continued,
            };
            run.error = error;
        });
    }

    fn change_run(&self, rule: &str, chat: &SessionId, change: impl FnOnce(&mut LimitRun)) {
        let changed = self.change(|saved| {
            let rule = saved.rules.iter_mut().find(|r| r.id == rule);
            let run = rule.and_then(|rule| {
                rule.runs
                    .iter_mut()
                    .find(|run| run.chat == *chat && run.state == LimitRunState::Waiting)
            });
            if let Some(run) = run {
                change(run);
            }
        });
        if let Err(e) = changed {
            eprintln!("a limit rule's run was not saved: {e}");
        }
    }

    fn note_run(&self, rule: &str, run: LimitRun) {
        let changed = self.change(|saved| {
            if let Some(rule) = saved.rules.iter_mut().find(|r| r.id == rule) {
                rule.runs.insert(0, run);
                rule.runs.truncate(RUNS_KEPT);
            }
        });
        if let Err(e) = changed {
            eprintln!("a limit rule's run was not saved: {e}");
        }
    }

    // ---- the switch chosen for all limits of an App ----

    async fn always_switch(&self, supervisor: &Arc<Supervisor>, session: &Session, target: &str) {
        let (moved, acted) = self.auto(&session.id, |auto| (auto.moved, auto.acted));
        if moved {
            return;
        }
        let from = supervisor.app_name(&session.harness);
        let name = supervisor.app_name(target);
        // Only the App the user chose. Another one could cost them more, or
        // ask them less.
        let apps = supervisor.apps_with_room(session).await;
        let running = supervisor.running_tasks(&session.id, false).await;
        let runs = running.is_ok_and(|t| t.iter().any(|t| t.state == TaskState::Running));
        let to = match apps.into_iter().find(|app| app.id == target) {
            None => Err(format!("{name} is not available here")),
            Some(app) if app.full => Err(format!("{name} has nothing left either")),
            Some(_) if !supervisor.permission_carries(session, target) => {
                Err(format!("{name} does not have this chat's permission"))
            }
            Some(_) if runs => Err("a command still runs in it".into()),
            Some(app) => Ok(app),
        };
        // The numbers took a while.
        let still = self.auto(&session.id, |auto| {
            let still = auto.acted == acted;
            auto.moved |= still && to.is_ok();
            still
        });
        if !still {
            return;
        }
        let to = match to {
            Ok(to) => to,
            Err(why) => {
                let text = format!(
                    "{from}'s limit is reached. This chat did not go on in {name}, because {why}."
                );
                let _ = supervisor.append_note(&session.id, text);
                return;
            }
        };
        let text = format!(
            "{from}'s limit is reached, so this chat goes on in {}. You chose this for every limit of {from}.",
            to.name
        );
        let _ = supervisor.append_note(&session.id, text);
        let went = supervisor
            .go_on(&session.id, GO_ON, Some(&to.id), acted)
            .await;
        if let Err(why) = went {
            let text = format!("RMA could not continue in {}: {why}", to.name);
            let _ = supervisor.append_note(&session.id, text);
        }
    }

    // ---- what is saved ----

    pub(crate) fn saved(&self) -> Saved {
        lock_recovering(&self.saved).clone()
    }

    pub(crate) fn change<T>(&self, change: impl FnOnce(&mut Saved) -> T) -> std::io::Result<T> {
        let answer = {
            let mut saved = lock_recovering(&self.saved);
            let mut new = saved.clone();
            let answer = change(&mut new);
            let raw = serde_json::to_vec_pretty(&new).map_err(std::io::Error::other)?;
            self.ctx.write_private(FILE, &raw)?;
            *saved = new;
            answer
        };
        self.ctx.notify_data_changed(CHANGED, None);
        Ok(answer)
    }

    pub(crate) fn header_values(&self, rule: &str) -> BTreeMap<String, String> {
        let kept = self.ctx.secrets().get(&format!("headers-{rule}"));
        match kept {
            Ok(Some(kept)) => serde_json::from_str(kept.expose()).unwrap_or_default(),
            Ok(None) => BTreeMap::new(),
            Err(e) => {
                eprintln!("a limit rule's headers cannot be read: {e}");
                BTreeMap::new()
            }
        }
    }

    pub(crate) fn keep_headers(
        &self,
        rule: &str,
        values: &BTreeMap<String, String>,
    ) -> Result<(), String> {
        let name = format!("headers-{rule}");
        let kept = if values.is_empty() {
            self.ctx.secrets().delete(&name).map(|_| ())
        } else {
            let raw = serde_json::to_string(values).map_err(|e| e.to_string())?;
            self.ctx.secrets().set(&name, &raw)
        };
        kept.map_err(|e| e.to_string())
    }

    /// Goes on by itself once the limit has reset.
    pub(crate) fn go_on_at_reset(&self, chat: &SessionId) -> Result<(), &'static str> {
        let supervisor = self.supervisor.upgrade().ok_or("RMA is closing.")?;
        let reset = supervisor
            .session(chat)
            .ok()
            .and_then(|session| session.limit?.reset)
            .ok_or("RMA does not know when this limit resets.")?;
        let next = LimitNext {
            at: reset + AFTER_RESET,
            text: GO_ON.into(),
            rule: None,
        };
        if !supervisor.set_limit_next(chat, Some(next)) {
            return Err("This chat's limit is over.");
        }
        self.look_now.notify_one();
        Ok(())
    }
}

fn in_words(seconds: u32) -> String {
    match seconds {
        0 => "a moment".into(),
        1 => "1 second".into(),
        s if s < 120 || s % 60 != 0 => format!("{s} seconds"),
        s => format!("{} minutes", s / 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn what_another_device_chose_leaves_this_computers_own_chats_alone() {
        let chat = |executor: Option<openremote_core::DeviceId>| -> Session {
            serde_json::from_value(json!({
                "id": SessionId::new(), "harness": "claude", "status": "idle",
                "executor": executor, "created_at": 1, "updated_at": 1, "next_turn": 1,
            }))
            .expect("a chat")
        };
        let (private, synced) = (chat(None), chat(Some(openremote_core::DeviceId::new())));
        let mut rule: LimitRule = serde_json::from_value(json!({
            "id": "r", "name": "r", "harness": "claude", "method": "POST",
            "url": "https://example.com", "wait_seconds": 1, "text": "continue",
            "enabled": true, "created_at": 1, "updated_at": 1,
        }))
        .expect("a rule");
        assert!(rule.is_for(&private) && rule.is_for(&synced));
        rule.from_peer = true;
        assert!(!rule.is_for(&private) && rule.is_for(&synced));

        let mut saved = Saved::default();
        saved.switches.insert("claude".into(), "codex".into());
        assert_eq!(saved.switch_for(&private).as_deref(), Some("codex"));
        saved.switches_from_peers.insert("claude".into());
        assert_eq!(saved.switch_for(&private), None);
        assert_eq!(saved.switch_for(&synced).as_deref(), Some("codex"));
    }
}

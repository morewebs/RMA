//! An App's plan limit, as a chat runs into it: noticing it, keeping it on
//! the chat, and going on after it. What is done about it is
//! [`crate::limits`]'s to say.

use std::sync::Arc;
use std::time::Duration;

use openremote_core::{ChatLimit, EventPayload, LimitNext, Session, SessionId, now_ms};
use serde::Serialize;
use serde_json::Value;

use super::{Steered, Supervisor, SupervisorError, Writer, lock_recovering, permissions};
use crate::limits::words::{self, Said};

/// A shorter wait is a slowdown, not a limit.
const LONG_WAIT_MS: u64 = 60_000;
/// So many short waits for one answer are a limit too.
const SHORT_WAITS: u32 = 3;
/// The longest message of an App about its own limit, in bytes.
const LAST_WORDS: usize = 400;
const STOPS_IN: Duration = Duration::from_secs(30);
/// How long a lead agent's list of Apps waits for their limits.
const LEAD_WAITS: Duration = Duration::from_secs(8);

tokio::task_local! {
    /// Set while RMA itself stops, moves and writes to a chat to go on with
    /// it. What the user does meanwhile runs elsewhere, and counts.
    static GOING_ON: ();
}

/// An App a stopped chat could go on in.
#[derive(Clone, Serialize)]
pub(crate) struct AppRoom {
    pub id: String,
    pub name: String,
    /// The share left of its tightest limit, in percent. None: not known.
    pub left: Option<u8>,
    pub reset: Option<i64>,
    pub full: bool,
    /// The user has chats with it.
    pub used: bool,
}

/// What is left of one account's tightest limit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Room {
    pub left: Option<u8>,
    /// When it resets. Of several used-up ones, the last.
    pub reset: Option<i64>,
}

/// Reads one account's row of `app_usage`. Limits of other models than the
/// chat's do not count.
pub(crate) fn room_in(row: &Value, model: Option<&str>, now: i64) -> Room {
    let empty = Vec::new();
    let windows = row["windows"].as_array().unwrap_or(&empty);
    let model = model.unwrap_or_default().to_ascii_lowercase();
    let mut room = Room::default();
    for window in windows {
        let for_others = window["group"]
            .as_str()
            .is_some_and(|group| model.is_empty() || !model.contains(&group.to_ascii_lowercase()));
        let Some(left) = window["left"].as_u64().filter(|_| !for_others) else {
            continue;
        };
        let reset = window["reset"].as_i64();
        // Numbers from before the reset say nothing about now.
        let left = match reset {
            Some(reset) if reset <= now => 100,
            _ => left.min(100) as u8,
        };
        let tighter = room.left.is_none_or(|least| left < least);
        let as_empty = left == 0 && room.left == Some(0) && reset > room.reset;
        if tighter || as_empty {
            room = Room {
                left: Some(left),
                reset,
            };
        }
    }
    room
}

/// What a lead agent reads about an App's limit. A wait, not a clock time:
/// a model does not know what time it is.
fn room_words(room: Room, now: i64) -> String {
    let Some(left) = room.left else {
        return "unknown".into();
    };
    let wait = room.reset.filter(|reset| *reset > now).map(|reset| {
        let minutes = ((reset - now) as u64).div_ceil(60_000);
        match minutes {
            0..60 => format!(", resets in {minutes}m"),
            60..2880 => format!(", resets in {}h", minutes.div_ceil(60)),
            _ => format!(", resets in {}d", minutes.div_ceil(1440)),
        }
    });
    format!("{left}% left{}", wait.unwrap_or_default())
}

impl Supervisor {
    pub(crate) fn set_limits(&self, limits: &Arc<crate::limits::Limits>) {
        let _ = self.limits.set(Arc::downgrade(limits));
    }

    fn chat_limits(&self) -> Option<Arc<crate::limits::Limits>> {
        self.limits.get()?.upgrade()
    }

    pub(crate) fn app_name(&self, harness: &str) -> String {
        self.harness_name(harness)
    }

    /// Changes the chat's limit, and tells the consoles when it is another.
    fn change_limit(&self, id: &SessionId, change: impl FnOnce(&mut Option<ChatLimit>)) -> bool {
        let events = self.with_store(|store| {
            let mut session = store.session(id)?.clone();
            let before = session.limit.clone();
            change(&mut session.limit);
            if session.limit == before {
                return Ok(Vec::new());
            }
            store.append_batch(*id, vec![EventPayload::SessionUpdated { session }])
        });
        match events {
            Ok(events) if events.is_empty() => false,
            Ok(events) => {
                self.publish_batch(id, &events);
                true
            }
            Err(e) => {
                eprintln!("chat {id}: its limit was not saved: {e}");
                false
            }
        }
    }

    // ---- noticing ----

    /// What a failed turn said last, for an App that gives no error with it:
    /// Claude Code says that its limit is reached as a message of its own.
    /// A longer text is an answer that may only be about limits.
    pub(super) fn last_words(&self, id: &SessionId, turn: u64) -> Option<String> {
        let events = self
            .with_store(|store| store.events_after(id, None))
            .unwrap_or_default();
        super::reading::last_reply(&events, Some(turn))
            .map(|(_, text)| text)
            .filter(|text| text.len() <= LAST_WORDS)
    }

    /// A turn failed with these words. `held`: messages were waiting behind it.
    pub(super) fn failed_at_limit(self: &Arc<Self>, id: &SessionId, text: &str, held: bool) {
        let Some(said) = words::said(text) else {
            return;
        };
        let reset = words::reset_in(text, &chrono::Local::now());
        if said == Said::UsedUp {
            self.limited(id, reset, held);
        }
        if said == Said::TooFast || reset.is_none() {
            self.ask_the_plan(id, held);
        }
    }

    /// The App waits for its model and asks again by itself.
    pub(super) fn retries_at_limit(
        self: &Arc<Self>,
        id: &SessionId,
        reason: &str,
        wait: Option<u64>,
    ) {
        let (Some(limits), Some(_)) = (self.chat_limits(), words::said(reason)) else {
            return;
        };
        let tries = limits.tried_again(id, self.current_turn(id));
        let long = wait.filter(|ms| *ms >= LONG_WAIT_MS);
        if long.is_none() && tries < SHORT_WAITS {
            return;
        }
        limits.waits_in_turn(id);
        let reset = words::reset_in(reason, &chrono::Local::now())
            .or_else(|| long.map(|ms| now_ms() + ms as i64));
        self.limited(id, reset, false);
        if reset.is_none() && tries <= SHORT_WAITS {
            self.ask_the_plan(id, false);
        }
    }

    /// Too many requests, or no word on the reset: the plan's own numbers say
    /// whether anything is left, and until when.
    fn ask_the_plan(self: &Arc<Self>, id: &SessionId, held: bool) {
        let (this, id, turn) = (Arc::clone(self), *id, self.current_turn(id));
        tokio::spawn(async move {
            let Ok(session) = this.session(&id) else {
                return;
            };
            let room = this.room_of(&session, true).await;
            // Whatever began in the meantime is not what failed, and another
            // App or account is not what was measured.
            let same = this.session(&id).is_ok_and(|now| {
                now.harness == session.harness && now.app_account_id == session.app_account_id
            });
            if room.left == Some(0) && same && this.current_turn(&id) == turn {
                this.limited(&id, room.reset, held);
            }
        });
    }

    fn limited(&self, id: &SessionId, reset: Option<i64>, held: bool) {
        let mut new = false;
        self.with_session_app(id, |harness, account| {
            self.change_limit(id, |limit| match limit {
                Some(limit) => {
                    let moved = |new: i64| limit.reset.is_none_or(|old| (old - new).abs() > 60_000);
                    if reset.is_some_and(moved) {
                        limit.reset = reset;
                    }
                    limit.held_queue |= held;
                }
                None => {
                    new = true;
                    *limit = Some(ChatLimit {
                        harness,
                        app_account_id: account,
                        reset,
                        since: now_ms(),
                        held_queue: held,
                        next: None,
                    });
                }
            });
        });
        if let Some(limits) = self.chat_limits().filter(|_| new) {
            limits.hit(*id);
        }
    }

    fn with_session_app(&self, id: &SessionId, then: impl FnOnce(String, Option<String>)) {
        if let Ok(session) = self.session(id) {
            then(session.harness, session.app_account_id);
        }
    }

    // ---- its end ----

    /// A turn completed, or another one begins.
    pub(super) fn limit_over(&self, id: &SessionId) {
        let mut dropped = None;
        self.change_limit(id, |limit| dropped = limit.take().and_then(|l| l.next));
        if let Some((limits, next)) = self.chat_limits().zip(dropped) {
            limits.dropped(id, &next);
        }
    }

    pub(super) fn turn_was_good(&self, id: &SessionId) {
        if let Some(limits) = self.chat_limits() {
            limits.all_good(id);
        }
        self.limit_over(id);
    }

    /// The model the App waited for speaks again, in the same turn.
    pub(super) fn speaks_again(&self, id: &SessionId) {
        if self.chat_limits().is_some_and(|limits| limits.speaks(id)) {
            self.limit_over(id);
        }
    }

    /// The user wrote to the chat or stopped it: they come first.
    pub(super) fn user_acted(&self, id: &SessionId) {
        if GOING_ON.try_with(|()| ()).is_ok() {
            return;
        }
        if let Some(limits) = self.chat_limits() {
            limits.user_acted(id);
            self.set_limit_next(id, None);
        }
    }

    /// The chat's turn was cut short. Whether RMA did that to go on with it.
    pub(super) fn ends_turn_to_go_on(&self, id: &SessionId, turn: u64) -> bool {
        self.chat_limits()
            .is_some_and(|limits| limits.ends_turn(id, turn))
    }

    // ---- going on ----

    /// Sets or drops what RMA does by itself. False when the chat has no limit
    /// any more.
    pub(crate) fn set_limit_next(&self, id: &SessionId, next: Option<LimitNext>) -> bool {
        let (mut there, mut dropped) = (false, None);
        self.change_limit(id, |limit| {
            if let Some(limit) = limit {
                there = true;
                dropped = std::mem::replace(&mut limit.next, next);
            }
        });
        if let Some((limits, dropped)) = self.chat_limits().zip(dropped) {
            limits.dropped(id, &dropped);
        }
        there
    }

    /// Takes it, so that it is done once.
    pub(crate) fn take_limit_next(&self, id: &SessionId) -> Option<LimitNext> {
        let mut taken = None;
        self.change_limit(id, |limit| {
            taken = limit.as_mut().and_then(|l| l.next.take())
        });
        taken
    }

    pub(crate) fn limits_waiting(&self) -> Vec<(SessionId, LimitNext)> {
        self.with_store(|store| {
            store
                .sessions()
                .into_iter()
                .filter(|session| store.executes_here(session))
                .filter_map(|session| Some((session.id, session.limit.as_ref()?.next.clone()?)))
                .collect()
        })
    }

    /// Whether this chat may go on in `to` with nobody looking: its permission
    /// means the same or less there. A chat nobody chose one for needs an App
    /// that has modes, because the others ask nothing.
    pub(crate) fn permission_carries(&self, session: &Session, to: &str) -> bool {
        let apps = self.harnesses();
        let app = |id: &str| apps.iter().find(|app| app.id == id);
        let Some(to) = app(to) else { return false };
        // A ChatGPT plan chat's permission is RMA's choice, and stays behind.
        let had = session
            .permission_mode
            .as_deref()
            .filter(|_| !self.on_plan(session));
        match had {
            Some(_) => permissions::carried(had, app(&session.harness), to).is_some(),
            None => {
                !to.permission_modes.is_empty() && to.permission_modes.iter().all(|m| !m.native)
            }
        }
    }

    /// When the chat's limit resets, if its plan says that nothing is left.
    pub(crate) async fn limit_still_there(&self, id: &SessionId) -> Option<i64> {
        let session = self.session(id).ok()?;
        let room = self.room_of(&session, true).await;
        room.reset.filter(|_| room.left == Some(0))
    }

    /// Goes on with a chat its limit stopped, in another App when one is
    /// named. A turn that still waits for its model is stopped first. False
    /// when the user has done something since `acted` was read
    /// ([`crate::limits::Limits::acted`]): that comes first.
    pub(crate) async fn go_on(
        self: &Arc<Self>,
        id: &SessionId,
        text: &str,
        to: Option<&str>,
        acted: u64,
    ) -> Result<bool, SupervisorError> {
        self.ensure_here(id)?;
        let limits = self
            .chat_limits()
            .ok_or_else(|| SupervisorError::Conflict("RMA is closing.".into()))?;
        let place = limits.place_of(id);
        let _one = place.lock().await;
        let turn = self.current_turn(id);
        let ending = limits.ending(id, turn);
        let untouched = || limits.acted(id) == acted;
        let went = GOING_ON
            .scope((), self.go_on_now(id, text, to, &untouched))
            .await;
        let ended = ending.turn_ended();
        drop(ending);
        // Its lead was not told of the end, because the worker was to go on.
        if ended && !matches!(went, Ok(true)) && !self.turn_running(id)? {
            self.team_held_turn_interrupted(id, turn).await;
        }
        went
    }

    async fn go_on_now(
        self: &Arc<Self>,
        id: &SessionId,
        text: &str,
        to: Option<&str>,
        untouched: &(dyn Fn() -> bool + Send + Sync),
    ) -> Result<bool, SupervisorError> {
        let mut unanswered = None;
        let went = self
            .go_on_or_keep(id, text, to, untouched, &mut unanswered)
            .await;
        if let Some(written) = unanswered {
            self.give_back(id, written).await;
        }
        went
    }

    /// Messages the App has not answered, when the chat does not go on after
    /// all: they wait in the queue, or for the end of the turn that would not
    /// stop.
    async fn give_back(&self, id: &SessionId, written: Steered) {
        if self.turn_running(id).unwrap_or(false) {
            if let Ok(entry) = self.entry(id).await {
                let mut process = lock_recovering(&entry.process);
                process.pending_steers.get_or_insert(written);
                return;
            }
        }
        let order = self.order_of(id).await;
        let _guard = match &order {
            Some(order) => Some(order.lock().await),
            None => None,
        };
        let kept = self.session(id).and_then(|session| {
            let mut queue = session.queue;
            queue.insert(0, written.into_queued());
            self.emit_queue(id, queue, true)
        });
        if let Err(e) = kept {
            eprintln!("chat {id}: a message could not be given back: {e}");
        }
    }

    /// `unanswered` is what the App took and has not answered. It is left
    /// there unless the chat went on with it.
    async fn go_on_or_keep(
        self: &Arc<Self>,
        id: &SessionId,
        text: &str,
        to: Option<&str>,
        untouched: &(dyn Fn() -> bool + Send + Sync),
        unanswered: &mut Option<Steered>,
    ) -> Result<bool, SupervisorError> {
        if !untouched() {
            return Ok(false);
        }
        let before = self.session(id)?;
        let limit = before
            .limit
            .ok_or_else(|| SupervisorError::Conflict("This chat's limit is over.".into()))?;
        let mut held = limit.held_queue;
        if self.turn_running(id)? {
            held |= !before.queue.is_empty() && !before.queue_paused;
            // Written while the App waited. The stop would start a turn for
            // them in the App whose limit is reached.
            let entry = self.entry(id).await?;
            {
                let _order = entry.order.lock().await;
                *unanswered = lock_recovering(&entry.process).pending_steers.take();
            }
            self.interrupt(id).await?;
            let stopped = tokio::time::timeout(STOPS_IN, async {
                while self.turn_running(id).unwrap_or(false) {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            });
            if stopped.await.is_err() {
                return Err(SupervisorError::Conflict(
                    "The App did not stop in time. Stop the chat and try again.".into(),
                ));
            }
        }
        if !untouched() {
            return Ok(false);
        }
        if let Some(to) = to {
            // This is the newer pick.
            self.set_next_app(id, None).await?;
            self.switch_harness(id, &before.harness, to, None).await?;
            // The other App reads them in the chat so far.
            *unanswered = None;
        }
        if !untouched() {
            return Ok(false);
        }
        if !self.session(id)?.status.is_alive() {
            self.resume(id).await?;
        }
        if !untouched() {
            return Ok(false);
        }
        match unanswered.as_ref() {
            Some(more) => {
                let text = format!("{text}\n\n{}", more.text);
                self.prompt_as(id, &text, Writer::default(), &more.images)
                    .await?;
                *unanswered = None;
            }
            None => self.prompt(id, text).await?,
        }
        if held {
            // Behind the message above, in the order they were written.
            if let Err(e) = self.queue_resume(id).await {
                eprintln!("chat {id}: its queue stays held: {e}");
            }
        }
        Ok(true)
    }

    // ---- which App has room ----

    async fn room_of(&self, session: &Session, refresh: bool) -> Room {
        // An endpoint of the user's own has nothing to do with the plan.
        if session.endpoint_id.is_some() {
            return Room::default();
        }
        let usage = self.app_usage(true, refresh).await;
        let row = usage["accounts"].as_array().and_then(|rows| {
            rows.iter().find(|row| {
                row["app"] == session.harness.as_str()
                    && row["id"].as_str() == session.app_account_id.as_deref()
            })
        });
        row.map_or(Room::default(), |row| {
            room_in(row, session.model.as_deref(), now_ms())
        })
    }

    /// The other Apps on this computer, the last used first.
    pub(crate) async fn apps_with_room(&self, session: &Session) -> Vec<AppRoom> {
        if !self.integration_level().allows_app_switch() {
            return Vec::new();
        }
        let usage = self.app_usage(true, false).await;
        let chats = self.sessions();
        let told = self.limits_here();
        let now = now_ms();
        let mut apps: Vec<(i64, AppRoom)> = self
            .harnesses()
            .into_iter()
            .filter(|app| {
                app.id != session.harness
                    && app.available
                    && app.enabled
                    && app.signed_in != Some(false)
            })
            .map(|app| {
                let own = |chat: &&Session| chat.harness == app.id;
                let last = chats
                    .iter()
                    .filter(own)
                    .filter_map(|c| c.last_prompt_at)
                    .max();
                let room = room_among(&usage, &told, &app.id, None, now);
                let app = AppRoom {
                    id: app.id,
                    name: app.name,
                    left: room.left,
                    reset: room.reset,
                    full: room.left == Some(0),
                    used: last.is_some(),
                };
                (last.unwrap_or(0), app)
            })
            .collect();
        apps.sort_by_key(|(last, _)| std::cmp::Reverse(*last));
        apps.into_iter().map(|(_, app)| app).collect()
    }

    /// The limit of each App with the account a worker would use there, in a
    /// lead agent's words. A slow check says "unknown" and is ready next time.
    pub(super) async fn limits_in_words(
        self: &Arc<Self>,
        apps: &[(&str, Option<&str>)],
    ) -> Vec<String> {
        let this = Arc::clone(self);
        let check = tokio::spawn(async move { this.app_usage(true, false).await });
        let usage = match tokio::time::timeout(LEAD_WAITS, check).await {
            Ok(Ok(usage)) => usage,
            _ => Value::Null,
        };
        let told = self.limits_here();
        let now = now_ms();
        apps.iter()
            .map(|(app, account)| room_words(room_among(&usage, &told, app, *account, now), now))
            .collect()
    }

    /// The limits of this computer's own sign-ins that stopped a chat. A
    /// synced chat ran into another computer's, and one on an endpoint of the
    /// user's own into that endpoint's.
    fn limits_here(&self) -> Vec<ChatLimit> {
        self.with_store(|store| {
            store
                .sessions()
                .into_iter()
                .filter(|chat| chat.endpoint_id.is_none() && store.executes_here(chat))
                .filter_map(|chat| chat.limit.clone())
                .collect()
        })
    }
}

/// What is left on one account of an App: by the plan's numbers, else by what
/// the App told a chat it stopped.
fn room_among(
    usage: &Value,
    told: &[ChatLimit],
    app: &str,
    account: Option<&str>,
    now: i64,
) -> Room {
    let row = usage["accounts"].as_array().and_then(|rows| {
        rows.iter()
            .find(|row| row["app"] == app && row["id"].as_str() == account)
    });
    let room = row.map_or(Room::default(), |row| room_in(row, None, now));
    if room.left.is_some() {
        return room;
    }
    let told = told
        .iter()
        .filter(|l| l.harness == app && l.app_account_id.as_deref() == account)
        .filter_map(|l| l.reset)
        .filter(|reset| *reset > now)
        .max();
    Room {
        left: told.map(|_| 0),
        reset: told,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_tightest_limit_that_counts_for_the_model_is_read() {
        let row = |windows: Value| json!({"app": "claude", "windows": windows});
        let room = |left, reset| Room { left, reset };
        let both = row(json!([
            {"left": 40, "reset": 2000, "group": null},
            {"left": 9, "reset": 9000, "group": null},
            {"left": 0, "reset": 5000, "group": "Opus"},
        ]));
        assert_eq!(
            room_in(&both, Some("sonnet"), 1000),
            room(Some(9), Some(9000))
        );
        assert_eq!(
            room_in(&both, Some("claude-opus-5"), 1000),
            room(Some(0), Some(5000))
        );
        // Both are used up: the chat goes on after the later one.
        let two = row(json!([{"left": 0, "reset": 9000}, {"left": 0, "reset": 5000}]));
        assert_eq!(room_in(&two, None, 1000), room(Some(0), Some(9000)));
        let old = row(json!([{"left": 0, "reset": 500}]));
        assert_eq!(room_in(&old, None, 1000).left, Some(100));
        assert_eq!(room_in(&row(json!([])), None, 1000), Room::default());
    }

    #[test]
    fn a_lead_reads_the_share_left_and_how_long_until_the_reset() {
        let words = |left, reset| room_words(Room { left, reset }, 1_000);
        assert_eq!(words(None, None), "unknown");
        assert_eq!(words(Some(40), None), "40% left");
        assert_eq!(words(Some(40), Some(900)), "40% left");
        assert_eq!(
            words(Some(0), Some(1_000 + 90_000)),
            "0% left, resets in 2m"
        );
        assert_eq!(
            words(Some(12), Some(1_000 + 3 * 3_600_000)),
            "12% left, resets in 3h"
        );
        assert_eq!(
            words(Some(12), Some(1_000 + 5 * 86_400_000)),
            "12% left, resets in 5d"
        );
    }

    #[test]
    fn an_account_is_read_by_its_own_row() {
        let usage = json!({"accounts": [
            {"app": "codex", "id": null, "windows": [{"left": 60, "reset": 9000}]},
            {"app": "codex", "id": "work", "windows": [{"left": 5, "reset": 9000}]},
        ]});
        let left = |app, account| room_among(&usage, &[], app, account, 1_000).left;
        assert_eq!(left("codex", None), Some(60));
        assert_eq!(left("codex", Some("work")), Some(5));
        assert_eq!(left("grok", None), None);
        assert_eq!(
            room_among(&Value::Null, &[], "codex", None, 1),
            Room::default()
        );
        // Without the plan's numbers, what the App told a chat counts.
        let told = [ChatLimit {
            harness: "grok".into(),
            app_account_id: None,
            reset: Some(9000),
            since: 1,
            held_queue: false,
            next: None,
        }];
        let room = |now| room_among(&usage, &told, "grok", None, now).left;
        assert_eq!((room(1_000), room(9_000)), (Some(0), None));
    }
}

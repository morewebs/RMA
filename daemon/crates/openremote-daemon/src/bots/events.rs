//! From something that happened to a run of a routine.
//!
//! One loop beside the clock (`scheduler.rs`), in the same task. It asks GitHub
//! for the routines that wait on it (`github_events.rs`), keeps the address
//! open (`address.rs`), hears of chats that end (`settle.rs`), and starts a run
//! for what is new the way the clock starts one. What counts as new, and how
//! often a run may start, is `openremote_bots::EventMemory`'s to say.
//!
//! With no routine that waits for an event, nothing here is asked or opened.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, PoisonError, RwLock};
use std::time::Duration;

use axum::extract::{Path as AxumPath, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use futures_util::StreamExt;
use futures_util::future::BoxFuture;
use openremote_bots::{
    EventKind, EventMemory, EventsStore, Happening, HeldReason, MergedRoutineRow, NewEventRoutine,
    Routine, RoutineError, RoutineEvent, now_ms,
};
use openremote_core::SessionId;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::{Mutex, Notify};

use super::address::{self, Door};
use super::github_events::{Source, Trouble, Watch};
use super::routes::{ApiError, ApiResult};
use super::{BotRuntimeBridge, BotsState, RunOf, scheduler};
use crate::github::{GhRunner, SystemGhRunner};

const EVERY: Duration = Duration::from_secs(30);
/// A chat has finished once nothing more was said for this long.
const QUIET_MS: i64 = 2 * 60 * 1_000;
/// So many Apps are started at a time.
const STARTS_AT_ONCE: usize = 4;
/// How old the answer to "who am I on GitHub" may be for the editor, where
/// somebody may just have signed in.
const LOGIN_NOW_MS: i64 = 15 * 1_000;
/// Somebody looks at the editor meanwhile, so a `gh` that hangs is not waited
/// for longer than this.
const LOGIN_WAIT: Duration = Duration::from_secs(5);

/// A chat a person started, after its last turn.
pub struct FinishedChat {
    /// Nothing runs or waits in it.
    pub at_rest: bool,
    pub turn: u64,
    pub facts: BTreeMap<String, String>,
}

/// What starts routines besides the clock.
pub(crate) struct Events {
    pub(super) store: EventsStore,
    wake: Notify,
    gh: RwLock<Arc<dyn GhRunner>>,
    watch: Mutex<Watch>,
}

impl Events {
    pub fn new(store: EventsStore) -> Self {
        Self {
            store,
            wake: Notify::new(),
            gh: RwLock::new(Arc::new(SystemGhRunner::default())),
            watch: Mutex::default(),
        }
    }

    /// Something changed: look now, not at the next round.
    pub fn wake(&self) {
        self.wake.notify_one();
    }

    fn gh(&self) -> Arc<dyn GhRunner> {
        Arc::clone(&self.gh.read().unwrap_or_else(PoisonError::into_inner))
    }

    #[cfg(test)]
    fn set_gh(&self, gh: Arc<dyn GhRunner>) {
        *self.gh.write().unwrap_or_else(PoisonError::into_inner) = gh;
    }
}

/// The routines an event may start now: switched on, of a bot that is.
pub(super) fn routines_on(state: &BotsState) -> Result<Vec<Routine>, RoutineError> {
    let mut routines = state.routines.list_routines()?;
    routines.retain(|r| r.enabled && r.event.is_some());
    if routines.is_empty() {
        return Ok(routines);
    }
    let bots = state.store.list_bots()?;
    routines.retain(|r| bots.iter().any(|bot| bot.id == r.bot_id && bot.is_active()));
    Ok(routines)
}

/// Offers one thing that came by itself. Says whether it is new.
pub(super) fn offer(
    state: &BotsState,
    routine: &Routine,
    one: Happening,
    now: i64,
) -> std::io::Result<bool> {
    let Some(event) = &routine.event else {
        return Ok(false);
    };
    state.events.store.with(&routine.id, |memory| {
        memory.watch(event, now);
        memory.offer(vec![one], now) > 0
    })
}

/// A chat's turn ended well.
pub(super) fn chat_finished(state: &BotsState, chat: &SessionId) {
    let routines = match routines_on(state) {
        Ok(routines) => routines,
        Err(e) => {
            eprintln!("warning: routines: {e}");
            return;
        }
    };
    let waits = |r: &&Routine| {
        r.event
            .as_ref()
            .is_some_and(|e| e.kind == EventKind::ChatFinished)
    };
    let mut waiting = routines.iter().filter(waits).peekable();
    if waiting.peek().is_none() {
        return;
    }
    let Some(finished) = state.runtime_bridge().and_then(|b| b.finished_chat(chat)) else {
        return;
    };
    let now = now_ms();
    for routine in waiting {
        let one = Happening {
            key: format!("chat:{chat}:{}", finished.turn),
            at_ms: now,
            ready_at_ms: now + QUIET_MS,
            finished: Some(chat.to_string()),
            ..Happening::default()
        };
        if let Err(e) = offer(state, routine, one, now) {
            eprintln!("warning: routine {}: a chat that finished: {e}", routine.id);
        }
    }
}

/// The loop. It ends with the task it runs in.
pub(super) async fn run(state: BotsState) {
    let mut door = None;
    loop {
        look(&state, &mut door, now_ms()).await;
        tokio::select! {
            () = tokio::time::sleep(EVERY) => {}
            () = state.events.wake.notified() => {}
        }
    }
}

/// One round. Says how many runs it started.
async fn look(state: &BotsState, door: &mut Option<Door>, now: i64) -> usize {
    let round = async {
        let known = state.routines.list_routines()?;
        let known: BTreeSet<String> = known
            .into_iter()
            .filter(|r| r.event.is_some())
            .map(|r| r.id)
            .collect();
        let on = routines_on(state)?;
        let ids = on.iter().map(|r| r.id.clone()).collect();
        state.events.store.keep(&known, &ids)?;
        Ok::<_, RoutineError>(on)
    };
    let on = match round.await {
        Ok(on) => on,
        // Without knowing what was handled, nothing is started.
        Err(e) => {
            eprintln!("warning: routines and their events: {e}");
            return 0;
        }
    };
    for routine in &on {
        if let Err(e) = begin(state, routine, now) {
            eprintln!("warning: routine {}: {e}", routine.id);
        }
    }
    ask_github(state, &on, now).await;
    tend_address(state, door, &on).await;

    let Some(bridge) = state.runtime_bridge() else {
        return 0;
    };
    let started = futures_util::stream::iter(on)
        .map(|routine| start(state, Arc::clone(&bridge), routine, now))
        .buffer_unordered(STARTS_AT_ONCE)
        .collect::<Vec<_>>()
        .await;
    started.into_iter().filter(|started| *started).count()
}

/// Watches from now on, and settles a start RMA did not live to see through.
fn begin(state: &BotsState, routine: &Routine, now: i64) -> Result<(), RoutineError> {
    let Some(event) = &routine.event else {
        return Ok(());
    };
    let began = state.events.store.with(&routine.id, |memory| {
        memory.watch(event, now);
        memory.unsettled().map(|batch| batch.at_ms)
    })?;
    let Some(began) = began else {
        return Ok(());
    };
    let ran = is_running(state, routine)
        || state
            .routines
            .list_runs(&routine.id)?
            .iter()
            .any(|run| run.started_at_ms >= began);
    state.events.store.with(&routine.id, |memory| match ran {
        true => memory.started(began),
        false => memory.not_started(now),
    })?;
    Ok(())
}

fn is_running(state: &BotsState, routine: &Routine) -> bool {
    state.is_running(&routine.bot_id, &RunOf::Routine(routine.id.clone()))
}

async fn ask_github(state: &BotsState, on: &[Routine], now: i64) {
    let mut lists: HashMap<Source, Vec<&Routine>> = HashMap::new();
    for routine in on {
        if let Some(event) = routine.event.as_ref().filter(|e| e.kind.asks_github()) {
            let source = Source::new(event.kind, event.repository.as_deref());
            lists.entry(source).or_default().push(routine);
        }
    }
    let wanted: Vec<Source> = lists.keys().cloned().collect();
    state.events.watch.lock().await.keep(&wanted);
    if lists.is_empty() {
        return;
    }
    let memories = state.events.store.all().unwrap_or_default();
    let gh = state.events.gh();
    for (source, routines) in lists {
        let is_new = |r: &&Routine| !memories.get(&r.id).is_some_and(EventMemory::is_primed);
        let new = routines.iter().any(is_new);
        // Let go between two lists: the editor asks who is signed in.
        let mut watch = state.events.watch.lock().await;
        if !watch.is_due(&source, new, now) {
            continue;
        }
        let sight = watch.look(gh.as_ref(), &source, now).await;
        drop(watch);
        for routine in routines {
            let told = state.events.store.with(&routine.id, |memory| match &sight {
                Ok(sight) => {
                    if let Some(me) = &sight.me {
                        memory.seen_as(me, now);
                    }
                    memory.checked_at_ms = Some(now);
                    memory.problem = None;
                    if !memory.is_primed() {
                        memory.prime(&sight.seen, now);
                    } else {
                        // Bots, and the bots they hand work to, use the same
                        // account as the user. So nothing it opened counts.
                        let own = |one: &Happening| {
                            sight.me.is_some() && one.facts.get("author") == sight.me.as_ref()
                        };
                        let (own, others): (Vec<_>, Vec<_>) =
                            sight.seen.iter().cloned().partition(own);
                        memory.pass_over(&own, HeldReason::OwnWork, now);
                        if source.kind == EventKind::IssueAssigned {
                            memory.offer_present(others, sight.whole, now);
                        } else {
                            memory.offer(others, now);
                        }
                    }
                }
                Err(Some(trouble)) => memory.problem = Some(trouble.words().to_string()),
                Err(None) => {}
            });
            if let Err(e) = told {
                eprintln!("warning: routine {}: {e}", routine.id);
            }
        }
    }
}

async fn tend_address(state: &BotsState, door: &mut Option<Door>, on: &[Routine]) {
    let waits = |r: &&Routine| {
        r.event
            .as_ref()
            .is_some_and(|e| e.kind == EventKind::AddressCalled)
    };
    let waiting: Vec<&Routine> = on.iter().filter(waits).collect();
    let problem = address::tend(door, state, !waiting.is_empty()).await.err();
    for routine in waiting {
        let _ = state.events.store.with(&routine.id, |memory| {
            memory.problem.clone_from(&problem);
        });
    }
}

/// Starts a run for what waits, if one may start. Says whether it did.
async fn start(
    state: &BotsState,
    bridge: Arc<dyn BotRuntimeBridge>,
    routine: Routine,
    now: i64,
) -> bool {
    // What comes meanwhile waits, and starts one run together.
    if is_running(state, &routine) {
        return false;
    }
    let store = &state.events.store;
    let batch = store.with(&routine.id, |memory| memory.next_batch(now));
    let mut batch = match batch {
        Ok(Some(batch)) => batch,
        Ok(None) => return false,
        Err(e) => {
            eprintln!("warning: routine {}: {e}", routine.id);
            return false;
        }
    };
    batch.events = batch
        .events
        .into_iter()
        .filter_map(|one| with_its_words(bridge.as_ref(), one))
        .collect();
    let settled = if batch.events.is_empty() {
        store.with(&routine.id, EventMemory::nothing_to_start)
    } else {
        let started = scheduler::start_due(state, bridge.as_ref(), &routine, &batch).await;
        let went = matches!(started, Some(Ok(_)));
        let settled = store.with(&routine.id, |memory| match started {
            Some(Ok(_)) => memory.started(now),
            Some(Err(_)) => memory.not_started(now),
            // The next round sees what it is now, if it is still on.
            None => memory.called_off(),
        });
        if went {
            return settled.is_ok();
        }
        settled
    };
    if let Err(e) = settled {
        eprintln!("warning: routine {}: {e}", routine.id);
    }
    false
}

/// A finished chat's words are read only now, so they are kept nowhere else.
/// None when the chat goes on again or is gone: its next end counts.
fn with_its_words(bridge: &dyn BotRuntimeBridge, mut one: Happening) -> Option<Happening> {
    if let Some(chat) = &one.finished {
        let chat = SessionId::parse(chat)?;
        let finished = bridge.finished_chat(&chat).filter(|chat| chat.at_rest)?;
        one.facts = finished.facts;
    }
    Some(one)
}

// ---- What the panel and the editor ask ----

pub(super) fn routes() -> Router<BotsState> {
    Router::new()
        .route("/event-routines", get(list_events).post(create))
        // The address holds its secret: this computer's owner alone sees it.
        .route(
            "/event-routines/{id}/address",
            get(read_address).post(renew_address),
        )
}

/// Rows of `GET /routines`, each event routine with what it does now.
pub(super) fn with_watch(state: &BotsState, rows: Vec<MergedRoutineRow>) -> Vec<Value> {
    let memories = match rows.iter().any(|row| row.event.is_some()) {
        true => state.events.store.all().unwrap_or_default(),
        false => BTreeMap::new(),
    };
    rows.into_iter()
        .map(|row| {
            let memory = memories.get(&row.id).filter(|_| row.event.is_some());
            let watch = memory.map(|m| {
                let held = m.held.map(|held| {
                    json!({
                        "text": held.why.words(), "at_ms": held.at_ms, "until_ms": held.until_ms
                    })
                });
                json!({
                    "checked_at_ms": m.checked_at_ms,
                    "happened_at_ms": m.happened_at_ms,
                    "started_at_ms": m.started_at_ms,
                    "waiting": m.waiting(),
                    "left_out": m.left_out(),
                    "problem": m.problem.as_ref().filter(|_| row.enabled),
                    "held": held,
                })
            });
            let mut row = json!(row);
            if let Some(watch) = watch {
                row["watch"] = watch;
            }
            row
        })
        .collect()
}

/// What can start a routine on this computer, and what is missing for it.
async fn list_events(State(state): State<BotsState>) -> Json<Value> {
    let gh = state.events.gh();
    // The loop may be asking GitHub, so its turn is waited for no longer than
    // the answer.
    let me = tokio::time::timeout(LOGIN_WAIT, async {
        let mut watch = state.events.watch.lock().await;
        watch.login(gh.as_ref(), LOGIN_NOW_MS, now_ms()).await
    });
    let repositories = async {
        match state.runtime_bridge() {
            Some(bridge) => bridge.repositories().await,
            None => Vec::new(),
        }
    };
    let (me, repositories) = tokio::join!(me, repositories);
    let me = me.unwrap_or(Err(Trouble::Offline));
    let needs = me.as_ref().err().map(|trouble| trouble.code());
    let events: Vec<Value> = EventKind::ALL
        .into_iter()
        .map(|kind| {
            let needs = needs.filter(|_| kind.asks_github());
            json!({ "kind": kind, "ready": needs.is_none(), "needs": needs })
        })
        .collect();
    Json(json!({ "events": events, "repositories": repositories }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateBody {
    bot_id: String,
    name: String,
    instruction: String,
    event: RoutineEvent,
    #[serde(default = "yes")]
    enabled: bool,
    #[serde(default)]
    replaces: Option<String>,
}

fn yes() -> bool {
    true
}

async fn create(
    State(state): State<BotsState>,
    Json(body): Json<CreateBody>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let _ = state.store.get_bot(&body.bot_id)?;
    let routine = state.routines.create_event_routine(NewEventRoutine {
        bot_id: body.bot_id,
        owner_id: "local".to_string(),
        name: body.name,
        instruction: body.instruction,
        event: body.event,
        enabled: body.enabled,
        replaces: body.replaces,
    })?;
    state.events.wake();
    Ok((StatusCode::CREATED, Json(json!({ "routine": routine }))))
}

async fn read_address(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<Value>> {
    address_of(&state, &id, false).await
}

async fn renew_address(
    State(state): State<BotsState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<Value>> {
    address_of(&state, &id, true).await
}

async fn address_of(state: &BotsState, id: &str, new: bool) -> ApiResult<Json<Value>> {
    let has_one = state.routines.list_routines()?.iter().any(|r| {
        let event = r.event.as_ref();
        r.id == id && event.is_some_and(|e| e.kind == EventKind::AddressCalled)
    });
    if !has_one {
        return Err(ApiError::not_found(format!(
            "routine '{id}' has no address"
        )));
    }
    let url = address::url_of(state, id, new).await;
    let url = url.map_err(ApiError::internal)?;
    state.events.wake();
    Ok(Json(json!({ "url": url })))
}

/// For [`BotRuntimeBridge::repositories`] where there are none.
pub(super) fn no_repositories<'a>() -> BoxFuture<'a, Vec<String>> {
    Box::pin(std::future::ready(Vec::new()))
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex as StdMutex;

    use openremote_bots::{BotConfig, BriefMode, RunOutcome, UNTRUSTED_PAYLOAD_TAG};
    use tempfile::TempDir;

    use super::super::github_events::tests::{FakeGh, NOW, at, run};
    use super::*;
    use crate::bots::{
        HandoffDispatchRequest, HandoffDispatchResult, RoutineEnd, ScheduledTurnRequest,
        WebhookTurnRequest,
    };
    use crate::github::{GhCommandOutput, GhInvocation, GithubError};

    const MINUTE: i64 = 60_000;

    type Meanwhile = StdMutex<Option<Box<dyn FnOnce() + Send>>>;

    #[derive(Default)]
    struct Bridge {
        /// Done while the App starts.
        meanwhile: Meanwhile,
        fails: StdMutex<bool>,
        started: StdMutex<Vec<ScheduledTurnRequest>>,
        chat: StdMutex<Option<bool>>,
    }

    impl BotRuntimeBridge for Bridge {
        fn execute_bot_handoff<'a>(
            &'a self,
            _: HandoffDispatchRequest,
        ) -> BoxFuture<'a, Result<HandoffDispatchResult, String>> {
            Box::pin(async { Err("not here".to_string()) })
        }

        fn trigger_scheduled_turn<'a>(
            &'a self,
            req: ScheduledTurnRequest,
        ) -> BoxFuture<'a, Result<String, String>> {
            Box::pin(async move {
                if let Some(happens) = self.meanwhile.lock().unwrap().take() {
                    happens();
                }
                if *self.fails.lock().unwrap() {
                    return Err("the App is not installed".to_string());
                }
                self.started.lock().unwrap().push(req);
                Ok("chat".to_string())
            })
        }

        fn trigger_webhook_turn<'a>(
            &'a self,
            _: WebhookTurnRequest,
        ) -> BoxFuture<'a, Result<String, String>> {
            Box::pin(async { Err("not here".to_string()) })
        }

        fn cancel_handoff<'a>(&'a self, _: &'a str) -> BoxFuture<'a, Result<bool, String>> {
            Box::pin(async { Ok(false) })
        }

        fn finished_chat(&self, _: &SessionId) -> Option<FinishedChat> {
            let at_rest = (*self.chat.lock().unwrap())?;
            Some(FinishedChat {
                at_rest,
                turn: 3,
                facts: BTreeMap::from([("last_reply".to_string(), "All done".to_string())]),
            })
        }
    }

    struct Setting {
        tmp: TempDir,
        state: BotsState,
        gh: Arc<FakeGh>,
        bridge: Arc<Bridge>,
    }

    fn open(dir: &TempDir) -> (BotsState, Arc<FakeGh>, Arc<Bridge>) {
        let state = BotsState::new(dir.path());
        let gh = Arc::new(FakeGh::default());
        let bridge = Arc::new(Bridge::default());
        state.events.set_gh(Arc::clone(&gh) as Arc<dyn GhRunner>);
        state.set_runtime_bridge(Arc::clone(&bridge) as Arc<dyn BotRuntimeBridge>);
        (state, gh, bridge)
    }

    impl Setting {
        fn new() -> Self {
            let tmp = TempDir::new().unwrap();
            let (state, gh, bridge) = open(&tmp);
            let bot = BotConfig::new("ops-bot", "Ops", "ops", "claude").unwrap();
            state.store.create_bot(&bot, "# Ops", "").unwrap();
            Self {
                tmp,
                state,
                gh,
                bridge,
            }
        }

        fn restart(&mut self) {
            (self.state, self.gh, self.bridge) = open(&self.tmp);
        }

        fn routine(&self, kind: EventKind, only_tells: bool) -> String {
            let new = NewEventRoutine {
                bot_id: "ops-bot".into(),
                owner_id: "local".into(),
                name: "Watch".into(),
                instruction: "Find out why".into(),
                event: RoutineEvent {
                    kind,
                    repository: kind.needs_repository().then(|| "acme/app".to_string()),
                    only_tells,
                    until: None,
                },
                enabled: true,
                replaces: None,
            };
            self.state.routines.create_event_routine(new).unwrap().id
        }

        fn failed(&self, runs: &[(u64, i64)]) {
            let runs: Vec<Value> = runs
                .iter()
                .map(|(id, ms)| run(*id, 1, "failure", &format!("branch-{id}"), *ms))
                .collect();
            self.gh
                .answer("200 OK", &[], &json!({ "workflow_runs": runs }));
        }

        fn sign_in(&self, name: Option<&str>) {
            *self.gh.me.lock().unwrap() = name.map(str::to_string);
        }

        fn page(&self, rows: &[Value]) {
            self.gh.answer("200 OK", &[], &json!(rows));
        }

        async fn look(&self, now: i64) -> usize {
            look(&self.state, &mut None, now).await
        }

        fn prompts(&self) -> Vec<String> {
            let started = self.bridge.started.lock().unwrap();
            started.iter().map(|req| req.prompt.clone()).collect()
        }

        fn watch_of(&self, id: &str) -> Value {
            let rows = with_watch(&self.state, self.state.routines.list_merged().unwrap());
            let row = rows.into_iter().find(|row| row["id"] == id).unwrap();
            row["watch"].clone()
        }
    }

    /// A `gh` that is slow enough for something to happen meanwhile.
    struct SlowGh {
        gh: Arc<FakeGh>,
        meanwhile: Meanwhile,
    }

    impl GhRunner for SlowGh {
        fn run<'a>(
            &'a self,
            asked: GhInvocation,
        ) -> BoxFuture<'a, Result<GhCommandOutput, GithubError>> {
            if let Some(happens) = self.meanwhile.lock().unwrap().take() {
                happens();
            }
            self.gh.run(asked)
        }
    }

    fn issue(number: u64, author: &str, ms: i64) -> Value {
        json!({
            "number": number, "title": format!("Issue {number}"), "user": { "login": author },
            "updated_at": at(ms), "created_at": at(ms), "head": { "ref": "b" },
            "repository": { "full_name": "acme/app" }
        })
    }

    /// A `gh` that never answers.
    struct StuckGh;

    impl GhRunner for StuckGh {
        fn run<'a>(
            &'a self,
            _: GhInvocation,
        ) -> BoxFuture<'a, Result<GhCommandOutput, GithubError>> {
            Box::pin(std::future::pending())
        }
    }

    #[tokio::test(start_paused = true)]
    async fn the_editor_does_not_wait_for_a_stuck_gh() {
        let set = Setting::new();
        set.state.events.set_gh(Arc::new(StuckGh));
        let asked = tokio::time::Instant::now();
        let Json(known) = list_events(State(set.state.clone())).await;
        assert!(asked.elapsed() < 2 * LOGIN_WAIT);
        for event in known["events"].as_array().unwrap() {
            let kind: EventKind = serde_json::from_value(event["kind"].clone()).unwrap();
            let needs = kind.asks_github().then_some("github_unreachable");
            assert_eq!(event["needs"].as_str(), needs, "{kind:?}");
        }
    }

    #[tokio::test]
    async fn nothing_is_asked_when_no_routine_waits() {
        let set = Setting::new();
        assert_eq!(set.look(NOW).await, 0);
        let id = set.routine(EventKind::CheckFailed, false);
        set.state.routines.pause_routine(&id).unwrap();
        assert_eq!(set.look(NOW).await, 0);
        assert_eq!(set.gh.count(), 0);
        assert!(!set.tmp.path().join("bot-events.json").exists());
    }

    #[tokio::test]
    async fn a_failed_check_starts_one_run_even_over_a_restart() {
        let mut set = Setting::new();
        let id = set.routine(EventKind::CheckFailed, false);
        set.failed(&[(1, NOW - MINUTE)]);
        assert_eq!(
            set.look(NOW).await,
            0,
            "what is there already starts nothing"
        );
        assert_eq!(set.look(NOW + MINUTE).await, 0);
        assert_eq!(set.gh.count(), 1, "not asked again so soon");

        let now = NOW + 2 * MINUTE;
        set.failed(&[(2, now), (1, NOW - MINUTE)]);
        assert_eq!(set.look(now).await, 1);
        let prompt = set.prompts().remove(0);
        assert!(prompt.starts_with("Find out why"));
        assert!(prompt.contains(&format!("<{UNTRUSTED_PAYLOAD_TAG}>")));
        assert!(prompt.contains("branch-2") && !prompt.contains("branch-1"));
        let req = set.bridge.started.lock().unwrap()[0].clone();
        assert_eq!(req.mode, BriefMode::Interactive);
        assert_eq!(req.run, RunOf::Routine(id.clone()));
        assert_eq!(set.watch_of(&id)["checked_at_ms"], now);
        // What others wrote is in no list of what the bot did.
        let activity = set.state.list_activity("ops-bot", 50).unwrap();
        assert!(!activity.is_empty());
        assert!(
            activity
                .iter()
                .all(|entry| !entry.summary.contains("branch-2"))
        );

        set.restart();
        let later = now + 2 * MINUTE;
        set.failed(&[(2, now), (1, NOW - MINUTE)]);
        assert_eq!(set.look(later).await, 0);
        assert!(set.prompts().is_empty());
    }

    #[tokio::test]
    async fn a_start_rma_did_not_live_to_see_is_settled_once() {
        let mut set = Setting::new();
        let id = set.routine(EventKind::CheckFailed, false);
        let begin = |state: &BotsState| {
            state
                .events
                .store
                .with(&id, |m| {
                    let event = state.routines.list_routines().unwrap()[0].event.clone();
                    m.watch(&event.unwrap(), NOW);
                    m.prime(&[], NOW);
                    let one = Happening {
                        key: "run:7:1".into(),
                        at_ms: NOW,
                        ..Happening::default()
                    };
                    m.offer(vec![one], NOW);
                    m.next_batch(NOW).unwrap();
                })
                .unwrap();
        };
        begin(&set.state);
        set.restart();
        // No run of it is known, so it is tried again after a moment.
        assert_eq!(set.look(NOW + 1).await, 0);
        assert_eq!(set.look(NOW + 2 * MINUTE).await, 1);
        assert_eq!(set.look(NOW + 4 * MINUTE).await, 0);

        // One whose run is on record is not.
        let mut set = Setting::new();
        let id = set.routine(EventKind::CheckFailed, false);
        let ended = RoutineEnd {
            outcome: RunOutcome::Succeeded,
            steps: 1,
            session_id: None,
            error: None,
            started_at: now_ms(),
        };
        set.state
            .events
            .store
            .with(&id, |m| {
                let event = set.state.routines.list_routines().unwrap()[0].event.clone();
                let at = now_ms() - MINUTE;
                m.watch(&event.unwrap(), at);
                m.prime(&[], at);
                let one = Happening {
                    key: "run:7:1".into(),
                    at_ms: at,
                    ..Happening::default()
                };
                m.offer(vec![one], at);
                m.next_batch(at).unwrap();
            })
            .unwrap();
        set.state.finish_routine_run(&id, ended).unwrap();
        set.restart();
        let now = now_ms();
        assert_eq!(set.look(now).await, 0);
        assert_eq!(set.look(now + 10 * MINUTE).await, 0);
    }

    #[tokio::test]
    async fn one_that_only_tells_only_looks() {
        let set = Setting::new();
        let _ = set.routine(EventKind::CheckFailed, true);
        set.failed(&[]);
        set.look(NOW).await;
        let now = NOW + 2 * MINUTE;
        set.failed(&[(2, now)]);
        assert_eq!(set.look(now).await, 1);
        let req = set.bridge.started.lock().unwrap()[0].clone();
        assert_eq!(req.mode, BriefMode::LookAround);
        assert!(req.prompt.contains("Nothing to report"));
    }

    #[tokio::test]
    async fn nothing_the_signed_in_account_opened_starts_a_routine() {
        for kind in [
            EventKind::PrOpened,
            EventKind::IssueOpened,
            EventKind::IssueAssigned,
        ] {
            let set = Setting::new();
            let id = set.routine(kind, false);
            set.sign_in(Some("me"));
            set.page(&[]);
            assert_eq!(set.look(NOW).await, 0);
            // No routine has ever run: a bot's chat may have opened it, or
            // another bot that was handed the work.
            let now = NOW + 2 * MINUTE;
            set.page(&[issue(1, "me", now)]);
            assert_eq!(set.look(now).await, 0, "{kind:?}");
            let held = set.watch_of(&id)["held"]["text"].clone();
            assert_eq!(held, HeldReason::OwnWork.words());
            let now = now + 2 * MINUTE;
            set.page(&[issue(2, "ann", now), issue(1, "me", now)]);
            assert_eq!(set.look(now).await, 1, "{kind:?}");
            let prompt = set.prompts().remove(0);
            assert!(prompt.contains("Issue 2") && !prompt.contains("Issue 1"));
        }
    }

    #[tokio::test]
    async fn nothing_starts_until_rma_knows_who_is_signed_in() {
        let set = Setting::new();
        let _ = set.routine(EventKind::PrOpened, false);
        set.sign_in(Some("me"));
        set.page(&[]);
        set.look(NOW).await;
        // The list can be had, and the name cannot.
        set.sign_in(None);
        let now = NOW + 2 * MINUTE;
        set.gh.answer("502 Bad Gateway", &[], &Value::Null);
        set.page(&[issue(1, "me", now), issue(2, "ann", now)]);
        assert_eq!(set.look(now).await, 0);
        set.gh.answers.lock().unwrap().clear();
        set.sign_in(Some("me"));
        let later = now + 5 * MINUTE;
        set.page(&[issue(1, "me", now), issue(2, "ann", now)]);
        assert_eq!(set.look(later).await, 1, "what came meanwhile is not lost");
        let prompt = set.prompts().remove(0);
        assert!(prompt.contains("Issue 2") && !prompt.contains("Issue 1"));
    }

    #[tokio::test]
    async fn another_account_does_not_start_on_its_old_issues() {
        let mut set = Setting::new();
        let _ = set.routine(EventKind::IssueAssigned, false);
        set.sign_in(Some("ann"));
        set.page(&[]);
        assert_eq!(set.look(NOW).await, 0);
        let old: Vec<Value> = (1..=20).map(|n| issue(n, "cy", NOW - MINUTE)).collect();
        // Also when the account changed while RMA was off.
        for (round, name) in [(1, "bob"), (2, "dee")] {
            if round == 2 {
                set.restart();
            }
            let now = NOW + round * 10 * MINUTE;
            set.sign_in(Some(name));
            set.page(&old);
            assert_eq!(set.look(now).await, 0, "{name}");
            let mut more = old.clone();
            more.push(issue(20 + u64::try_from(round).unwrap(), "cy", now));
            set.page(&more);
            assert_eq!(set.look(now + 2 * MINUTE).await, 1, "{name}");
            assert_eq!(set.prompts().last().unwrap().matches("Issue ").count(), 1);
        }
    }

    #[tokio::test]
    async fn a_routine_stopped_while_rma_looks_does_not_start() {
        type Change = fn(&BotsState, &str);
        let changes: [(&str, Change); 4] = [
            ("off", |state, id| {
                state.routines.pause_routine(id).unwrap();
            }),
            ("gone", |state, id| {
                assert!(state.routines.delete_routine(id).unwrap());
            }),
            ("changed", |state, id| {
                let edit = openremote_bots::RoutineEdit {
                    instruction: Some("Only count them".into()),
                    ..Default::default()
                };
                state.routines.edit_row(id, &edit).unwrap();
            }),
            ("its bot is off", |state, _| {
                let mut bot = state.store.get_bot("ops-bot").unwrap();
                bot.paused = true;
                state.store.save_bot(&bot).unwrap();
            }),
        ];
        for (what, change) in changes {
            // While GitHub is asked, and while the App starts.
            for late in [false, true] {
                let set = Setting::new();
                let id = set.routine(EventKind::CheckFailed, false);
                set.failed(&[]);
                set.look(NOW).await;
                let now = NOW + 2 * MINUTE;
                set.failed(&[(2, now)]);
                let (state, of) = (set.state.clone(), id.clone());
                let happens: Box<dyn FnOnce() + Send> = Box::new(move || change(&state, &of));
                if late {
                    *set.bridge.meanwhile.lock().unwrap() = Some(happens);
                    // As the bridge says when it finds the routine changed.
                    *set.bridge.fails.lock().unwrap() = true;
                } else {
                    set.state.events.set_gh(Arc::new(SlowGh {
                        gh: Arc::clone(&set.gh),
                        meanwhile: StdMutex::new(Some(happens)),
                    }));
                }
                assert_eq!(set.look(now).await, 0, "{what}, {late}");
                assert!(set.prompts().is_empty(), "{what}, {late}");
                let runs = set.state.routines.list_runs(&id).unwrap();
                assert!(runs.is_empty(), "{what}, {late}: no failure of its own");

                *set.bridge.fails.lock().unwrap() = false;
                let goes_on = usize::from(what == "changed");
                assert_eq!(set.look(now + 1).await, goes_on, "{what}, {late}");
                if goes_on == 1 {
                    assert!(set.prompts()[0].starts_with("Only count them"));
                }
            }
        }
    }

    #[tokio::test]
    async fn a_fix_that_keeps_failing_runs_three_times_a_day() {
        let set = Setting::new();
        let id = set.routine(EventKind::CheckFailed, false);
        set.failed(&[]);
        set.look(NOW).await;
        // Each run pushes to the branch, and its check fails again.
        let mut started = Vec::new();
        for n in 1..=40_i64 {
            let now = NOW + n * 30 * MINUTE;
            let failed = run(n.unsigned_abs(), 1, "failure", "fix-it", now);
            let page = json!({ "workflow_runs": [failed] });
            set.gh.answer("200 OK", &[], &page);
            if set.look(now).await == 1 {
                started.push(n);
            }
        }
        assert_eq!(started, [1, 2, 3]);
        let held = set.watch_of(&id)["held"]["text"].clone();
        assert_eq!(held, HeldReason::SameThing.words());
    }

    #[tokio::test]
    async fn a_repository_out_of_sight_is_said_and_nothing_starts() {
        let set = Setting::new();
        let id = set.routine(EventKind::CheckFailed, false);
        set.gh.answer("404 Not Found", &[], &json!({}));
        assert_eq!(set.look(NOW).await, 0);
        let said = set.watch_of(&id)["problem"].as_str().unwrap().to_string();
        assert_eq!(said, Trouble::Unseen.words());
    }

    #[tokio::test]
    async fn a_chat_starts_a_routine_once_it_is_quiet() {
        let set = Setting::new();
        let _ = set.routine(EventKind::ChatFinished, false);
        let chat = SessionId::parse("018f0000-0000-7000-8000-000000000001").unwrap();
        // A chat of a bot, or one an agent drives: the bridge knows none.
        chat_finished(&set.state, &chat);
        *set.bridge.chat.lock().unwrap() = Some(true);
        chat_finished(&set.state, &chat);
        chat_finished(&set.state, &chat);
        let now = now_ms();
        assert_eq!(set.look(now).await, 0);
        assert_eq!(set.look(now + 3 * MINUTE).await, 1);
        assert!(set.prompts()[0].contains("All done"));
        assert_eq!(set.look(now + 6 * MINUTE).await, 0);
        assert_eq!(set.gh.count(), 0);
        let kept = std::fs::read_to_string(set.tmp.path().join("bot-events.json")).unwrap();
        assert!(
            !kept.contains("All done"),
            "its words are kept nowhere else"
        );
    }

    #[tokio::test]
    async fn a_start_that_fails_keeps_its_events() {
        let set = Setting::new();
        let _ = set.routine(EventKind::CheckFailed, false);
        set.failed(&[]);
        set.look(NOW).await;
        *set.bridge.fails.lock().unwrap() = true;
        let now = NOW + 2 * MINUTE;
        set.failed(&[(2, now)]);
        assert_eq!(set.look(now).await, 0);
        *set.bridge.fails.lock().unwrap() = false;
        assert_eq!(set.look(now + MINUTE).await, 1);
        assert!(set.prompts()[0].contains("branch-2"));
    }

    #[tokio::test]
    async fn the_editor_hears_what_each_event_needs() {
        let set = Setting::new();
        set.gh
            .answers
            .lock()
            .unwrap()
            .push(Err(crate::github::GithubError::GhNotInstalled));
        let Json(said) = list_events(State(set.state.clone())).await;
        let of = |kind: &str| {
            let events = said["events"].as_array().unwrap();
            events.iter().find(|e| e["kind"] == kind).unwrap().clone()
        };
        assert_eq!(of("check_failed")["needs"], "gh_missing");
        assert_eq!(of("chat_finished")["ready"], true);
        set.gh.answer("200 OK", &[], &json!({ "login": "me" }));
        let Json(said) = list_events(State(set.state.clone())).await;
        let events = said["events"].as_array().unwrap();
        assert!(events.iter().all(|event| event["ready"] == true));
    }
}

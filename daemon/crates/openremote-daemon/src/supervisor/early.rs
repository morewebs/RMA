//! Apps started before the first message, so that sending it does not wait
//! for them: the one a new chat is about to use, from the moment its App is
//! chosen, and a stopped chat's, from the moment the user writes in it.
//!
//! An App started for a chat that does not exist yet is in no list and on no
//! other device. Only its own calls find it, by the id the chat will have.

use tokio::sync::watch;

use super::*;

/// The Apps that keep one process for the whole chat. The others start one
/// for each message, so there is nothing to start ahead.
const STAYS_UP: [&str; 5] = ["claude", "codex", "opencode", "pi", "muse"];

/// How long an App nobody has written to is kept.
const KEPT: Duration = Duration::from_secs(5 * 60);

/// What a new chat is asked for. An App started ahead is used only by a chat
/// asked for in the same words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Wanted {
    pub harness: String,
    pub workspace: Option<std::path::PathBuf>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub permission_mode: Option<String>,
    pub fast: bool,
    pub executor: Option<openremote_core::DeviceId>,
    pub endpoint_id: Option<String>,
    pub app_account_id: Option<String>,
}

/// The App started ahead. `up` is held while it starts, and is empty when it
/// could not.
struct Early {
    wanted: Wanted,
    id: SessionId,
    until: Instant,
    up: Arc<AsyncMutex<Option<Up>>>,
}

/// A stopped chat's App that is up again, before anyone has written to it.
struct Awake {
    process: Uuid,
    turn: u64,
    until: Instant,
    /// RMA had put the chat to sleep. Unused, it sleeps on.
    slept: bool,
}

/// An App that takes longer to go is not waited for.
const FALLS_ASLEEP_IN: Duration = Duration::from_secs(30);

#[derive(Default)]
pub(super) struct EarlyStarts {
    new: StdMutex<Option<Early>>,
    /// The stopped chats whose App is on its way up.
    waking: StdMutex<HashMap<SessionId, watch::Receiver<()>>>,
    awake: StdMutex<HashMap<SessionId, Awake>>,
}

/// A chat's place among those waking up, given back however that ends.
struct WakingMark {
    supervisor: Arc<Supervisor>,
    id: SessionId,
    _over: watch::Sender<()>,
}

impl Drop for WakingMark {
    fn drop(&mut self) {
        lock_recovering(&self.supervisor.early.waking).remove(&self.id);
    }
}

impl Supervisor {
    /// Start the App of a chat the user is about to begin. Says whether one
    /// is up or on its way. What goes wrong is not said here: the chat
    /// itself meets it when it starts.
    pub(crate) fn start_early(self: &Arc<Self>, wanted: Wanted) -> bool {
        if !STAYS_UP.contains(&wanted.harness.as_str()) || self.is_leaving() {
            return false;
        }
        let up = Arc::new(AsyncMutex::new(None));
        let mut place = Arc::clone(&up)
            .try_lock_owned()
            .expect("nobody else has it yet");
        let id = SessionId::new();
        let before = {
            let mut slot = lock_recovering(&self.early.new);
            let until = Instant::now() + KEPT;
            if let Some(early) = slot.as_mut().filter(|early| early.wanted == wanted) {
                early.until = until;
                return true;
            }
            slot.replace(Early {
                wanted: wanted.clone(),
                id,
                until,
                up,
            })
        };
        let this = Arc::clone(self);
        tokio::spawn(async move {
            if let Some(before) = before {
                let other = Arc::clone(&this);
                tokio::spawn(async move { other.end_early(before).await });
            }
            *place = this.bring_up_early(id, wanted).await;
            let failed = place.is_none();
            drop(place);
            if failed {
                // The next ask tries again.
                this.take_early_if(|early| early.id == id);
                return;
            }
            this.end_early_when_unused(id).await;
        });
        true
    }

    async fn bring_up_early(self: &Arc<Self>, id: SessionId, wanted: Wanted) -> Option<Up> {
        let draft = self.draft_early(id, wanted)?;
        self.app_needed(&draft.session.harness).await.ok()?;
        self.with_store(|s| s.expect_session(draft.session.clone()));
        let up = self
            .bring_up(
                &draft.session,
                draft.backend,
                draft.binding,
                draft.account,
                None,
            )
            .await
            .ok();
        if up.is_none() {
            self.with_store(|s| s.forget_expected(&id));
        }
        up
    }

    /// The chat as it would be recorded now. None for one that can't start,
    /// and for a ChatGPT plan's, whose token is taken when it does.
    fn draft_early(&self, id: SessionId, wanted: Wanted) -> Option<Draft> {
        let synced = wanted.executor.is_some();
        let (endpoint_id, app_account_id) = self
            .chatgpt_mode(
                &wanted.harness,
                wanted.endpoint_id,
                wanted.app_account_id,
                synced,
            )
            .ok()?;
        if app_account_id
            .as_deref()
            .is_some_and(|account| self.is_plan_account(account))
        {
            return None;
        }
        self.draft_new_chat(
            id,
            &wanted.harness,
            wanted.workspace,
            wanted.model,
            wanted.effort,
            wanted.permission_mode,
            wanted.fast,
            wanted.executor,
            endpoint_id,
            app_account_id,
            None,
            None,
            None,
            Vec::new(),
            None,
            None,
            false,
        )
        .ok()
    }

    /// The App started ahead for this chat, once it is up. None when there is
    /// none, when it has gone since, and when it was started with something
    /// that has changed: another key, plugin or server.
    pub(super) async fn take_early(self: &Arc<Self>, wanted: &Wanted) -> Option<(Session, Up)> {
        let early = self.take_early_if(|early| early.wanted == *wanted)?;
        let id = early.id;
        let mut up = early.up.lock().await.take()?;
        let now = self.draft_early(id, wanted.clone()).filter(|now| {
            let binding = now.binding.as_ref();
            let endpoint = binding.map(|b| b.endpoint.clone());
            let opts = self.start_options(&now.session, endpoint, now.account.clone(), None);
            let shared = binding.is_some_and(|b| b.grant.is_some());
            shared == up.grant.is_some()
                && opts.is_ok_and(|opts| same_start(&opts, &up.opts, shared))
        });
        let alive = up.still_there();
        let Some(now) = now.filter(|_| alive) else {
            self.let_go(id, up).await;
            return None;
        };
        self.with_store(|s| s.forget_expected(&id));
        Some((now.session, up))
    }

    fn take_early_if(&self, fits: impl FnOnce(&Early) -> bool) -> Option<Early> {
        let mut slot = lock_recovering(&self.early.new);
        if slot.as_ref().is_some_and(fits) {
            slot.take()
        } else {
            None
        }
    }

    /// Ends the App started ahead for a new chat, if there is one.
    pub(super) async fn end_early_start(&self) {
        if let Some(early) = self.take_early_if(|_| true) {
            self.end_early(early).await;
        }
    }

    async fn end_early(&self, early: Early) {
        // A start under way ends first: only then is there an App to end.
        if let Some(up) = early.up.lock().await.take() {
            self.let_go(early.id, up).await;
        }
    }

    async fn let_go(&self, id: SessionId, mut up: Up) {
        self.with_store(|s| s.forget_expected(&id));
        drop(up.rx);
        up.driver.discard().await;
    }

    async fn end_early_when_unused(&self, id: SessionId) {
        loop {
            let until = match lock_recovering(&self.early.new).as_ref() {
                Some(early) if early.id == id => early.until,
                _ => return,
            };
            tokio::time::sleep_until(until.into()).await;
            let over = |early: &Early| early.id == id && early.until <= Instant::now();
            if let Some(early) = self.take_early_if(over) {
                return self.end_early(early).await;
            }
        }
    }

    /// Start a stopped chat's App because the user is writing to it. It is
    /// as stopped as it was for everyone else until the message comes, and
    /// is stopped again when none does. `slept`: RMA had ended the App by
    /// itself ([`Self::sleeps`], read before the wake is noted), so it sleeps
    /// again then, and the next message wakes it.
    pub(crate) async fn wake(
        self: &Arc<Self>,
        id: &SessionId,
        slept: bool,
    ) -> Result<Session, SupervisorError> {
        self.ensure_here(id)?;
        let session = self.session(id)?;
        if session.status.is_alive() {
            self.still_writing(id);
            return Ok(session);
        }
        if session.next_app.is_some() {
            return Err(SupervisorError::Conflict(
                "This chat goes on in another App with its next message.".into(),
            ));
        }
        let (over, waking) = watch::channel(());
        let mark = {
            let mut places = lock_recovering(&self.early.waking);
            if places.contains_key(id) {
                None
            } else {
                places.insert(*id, waking);
                Some(WakingMark {
                    supervisor: Arc::clone(self),
                    id: *id,
                    _over: over,
                })
            }
        };
        let Some(mark) = mark else {
            self.woken(id).await;
            return self.session(id);
        };
        let (this, id) = (Arc::clone(self), *id);
        outlive_the_caller(async move {
            let _mark = mark;
            let _change = Moving::reserve(&id)?;
            let session = this.start_again(&id, false).await?;
            this.sleep_unless_used(&id, session.next_turn, slept).await;
            Ok(session)
        })
        .await
    }

    /// Waits for the chat's App when it is already on its way up. Says
    /// whether it came.
    pub(super) async fn woken(&self, id: &SessionId) -> bool {
        let waking = lock_recovering(&self.early.waking).get(id).cloned();
        let Some(mut waking) = waking else {
            return false;
        };
        // The sender only ever goes: that is the end of the start.
        while waking.changed().await.is_ok() {}
        self.session(id).is_ok_and(|s| s.status.is_alive())
    }

    /// The chat goes on: its App is no longer one nobody asked for.
    pub(super) fn keeps_awake(&self, id: &SessionId) {
        lock_recovering(&self.early.awake).remove(id);
    }

    fn still_writing(&self, id: &SessionId) {
        if let Some(awake) = lock_recovering(&self.early.awake).get_mut(id) {
            awake.until = Instant::now() + KEPT;
        }
    }

    async fn sleep_unless_used(self: &Arc<Self>, id: &SessionId, turn: u64, slept: bool) {
        let Ok(entry) = self.entry(id).await else {
            return;
        };
        let process = lock_recovering(&entry.process).generation;
        let awake = Awake {
            process,
            turn,
            until: Instant::now() + KEPT,
            slept,
        };
        lock_recovering(&self.early.awake).insert(*id, awake);
        let (this, id) = (Arc::downgrade(self), *id);
        tokio::spawn(async move {
            loop {
                let until = {
                    let Some(this) = this.upgrade() else { return };
                    let awake = lock_recovering(&this.early.awake);
                    match awake.get(&id) {
                        Some(awake) if awake.process == process => awake.until,
                        _ => return,
                    }
                };
                tokio::time::sleep_until(until.into()).await;
                let Some(this) = this.upgrade() else { return };
                let unused = {
                    let mut awake = lock_recovering(&this.early.awake);
                    match awake.get(&id) {
                        Some(a) if a.process == process && a.until <= Instant::now() => {
                            awake.remove(&id)
                        }
                        Some(a) if a.process == process => continue,
                        _ => return,
                    }
                };
                if let Some(unused) = unused {
                    this.back_to_sleep(&id, unused).await;
                }
                return;
            }
        });
    }

    async fn back_to_sleep(&self, id: &SessionId, unused: Awake) {
        let Ok(session) = self.session(id) else {
            return;
        };
        let quiet = matches!(
            session.status,
            SessionStatus::Idle | SessionStatus::Starting
        ) && session.next_turn == unused.turn;
        if quiet && self.is_current_process(id, unused.process).await {
            // Its next message has to wake it again.
            if let Some(tracker) = self.lifecycle.get().filter(|_| unused.slept) {
                lock_recovering(tracker).mark_sleeping(*id, None, now_ms());
            }
            // Not a wish: nobody asked for it to stop.
            let _ = self.stop_driver(id, StopFor::Restart).await;
        }
    }
}

impl Up {
    /// Whether the App is still there. What it has said so far is kept for
    /// the chat.
    fn still_there(&mut self) -> bool {
        loop {
            match self.rx.try_recv() {
                Ok(DriverEvent::StdoutClosed) => return false,
                Ok(event) => self.held.push_back(event),
                Err(mpsc::error::TryRecvError::Empty) => return true,
                Err(mpsc::error::TryRecvError::Disconnected) => return false,
            }
        }
    }
}

impl Supervisor {
    /// Whether the chat has nothing to do, can go on later, and is no part of
    /// a team: agents write only to those that are up.
    pub(crate) fn is_at_rest(&self, id: &SessionId) -> bool {
        self.session(id).is_ok_and(|session| {
            STAYS_UP.contains(&session.harness.as_str())
                && session.parent.is_none()
                && crate::idle_sleep::at_rest(&session)
        }) && !self.sessions().iter().any(|other| {
            other.status.is_alive() && other.parent.as_ref().is_some_and(|p| p.chat == *id)
        })
    }

    /// End the App of a chat nobody uses. Its next message starts it again.
    pub(crate) async fn sleep(&self, id: &SessionId) -> Result<Session, SupervisorError> {
        self.stop_driver(id, StopFor::Idle).await
    }

    /// Whether RMA ended the chat's App by itself, or is about to.
    pub(crate) fn sleeps(&self, id: &SessionId) -> bool {
        self.lifecycle.get().is_some_and(|tracker| {
            lock_recovering(tracker)
                .get(*id)
                .is_some_and(|chat| chat.state == crate::lifecycle::SleepState::Sleeping)
        })
    }

    /// RMA ended this App by itself, so whoever writes to the chat need not
    /// know. One a person stopped stays stopped.
    pub(super) async fn wake_if_asleep(&self, id: &SessionId) -> Result<(), SupervisorError> {
        if !self.sleeps(id) {
            return Ok(());
        }
        // Its App may be on its way out: the next one starts when it is gone.
        let gone = tokio::time::timeout(FALLS_ASLEEP_IN, async {
            while self
                .entry(id)
                .await
                .is_ok_and(|entry| entry.stopping.load(AtomicOrdering::SeqCst))
            {
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        });
        if gone.await.is_err() {
            return Err(SupervisorError::Conflict("The chat is stopping.".into()));
        }
        if self.session(id)?.status.is_alive() {
            return Ok(());
        }
        match self.this.upgrade() {
            Some(this) => Box::pin(async move { this.resume(id).await.map(|_| ()) }).await,
            None => Ok(()),
        }
    }
}

/// Whether two starts are the same to the App. A chat on RMA's own gateway
/// gets a new address and key each time, for the same connection.
fn same_start(
    a: &openremote_harness::SpawnOptions,
    b: &openremote_harness::SpawnOptions,
    on_gateway: bool,
) -> bool {
    // Secrets are not in what `Debug` writes, so they are compared apart.
    let parts = |opts: &openremote_harness::SpawnOptions| {
        let mut opts = opts.clone();
        let mut keys = Vec::new();
        if let Some(endpoint) = &mut opts.endpoint {
            if on_gateway {
                endpoint.base_url.clear();
            } else if let Some(key) = &endpoint.secret {
                keys.push(key.expose_secret().to_string());
            }
        }
        if let Some((_, key)) = opts.account.as_ref().and_then(|a| a.secret.as_ref()) {
            keys.push(key.expose_secret().to_string());
        }
        (format!("{opts:?}"), keys)
    };
    parts(a) == parts(b)
}

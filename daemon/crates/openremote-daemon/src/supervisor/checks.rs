//! The Apps' facts over the daemon's life: served from memory at the start,
//! asked again behind the user, and replaced whenever something changes them.

use super::*;
use crate::app_checks::{self, Checks, Found};

/// How many Apps are asked at once while the app is starting. Each is a
/// heavy program, and the window is drawing itself at the same time.
const AT_ONCE: usize = 3;

/// How long the checks hold back when memory already answers everything.
const HOLD: Duration = Duration::from_millis(1500);

/// How often the console's visits make RMA look for Apps installed meanwhile.
/// Only files are looked at.
const LOOK_EVERY: Duration = Duration::from_secs(15);

/// How long after each silence Codex is asked again.
const CODEX_AGAIN: [Duration; 3] = [
    Duration::from_secs(10),
    Duration::from_secs(30),
    Duration::from_secs(120),
];

/// The last look for Apps installed since the last check.
#[derive(Default)]
pub(super) struct AppLook {
    at: Option<Instant>,
    /// The Apps it found that RMA does not offer. Asking them again did not
    /// help, so the same ones are not asked at every look.
    seen: Vec<String>,
}

/// The longest a chat waits for its App to be checked. An App waited for is
/// asked at once, and the slowest answer, which of several OpenCodes to run,
/// gives up on its own before this.
const CONFIRM_BOUND: Duration = Duration::from_secs(35);

impl Supervisor {
    /// Ask the Apps about themselves in the background, the one last used
    /// first. The registry this supervisor was built with stands until then.
    pub(crate) fn start_app_checks(self: &Arc<Self>, mut found: Found) {
        let ticket = self.check_ticket();
        let (known, complete) = {
            let registry = self.registry.read().expect("registry lock");
            (registry.checks().clone(), registry.is_complete())
        };
        let recent = self.with_store(|s| {
            s.sessions()
                .into_iter()
                .max_by_key(|session| session.updated_at)
                .map(|session| session.harness.clone())
        });
        let (want, wanted) = tokio::sync::mpsc::unbounded_channel();
        *lock_recovering(&self.check_wanted) = Some(want);
        self.checking.send_replace(true);
        let this = Arc::downgrade(self);
        let task = tokio::spawn(async move {
            // However this ends, nobody waits for it afterwards.
            struct Done(Weak<Supervisor>);
            impl Drop for Done {
                fn drop(&mut self) {
                    if let Some(supervisor) = self.0.upgrade() {
                        supervisor.checking.send_replace(false);
                    }
                }
            }
            let _done = Done(this.clone());
            if complete {
                tokio::time::sleep(HOLD).await;
            }
            let mut checks = app_checks::run(
                &found,
                known,
                recent.as_deref(),
                AT_ONCE,
                Some(wanted),
                |checks| {
                    if let Some(supervisor) = this.upgrade() {
                        supervisor.put_registry(HarnessRegistry::build(&found, checks), ticket);
                    }
                },
            )
            .await;
            let moved = app_checks::leave_refused_codex(&mut found, &mut checks).await;
            if let Some(supervisor) = this.upgrade() {
                if moved {
                    supervisor.put_registry(HarnessRegistry::build(&found, &checks), ticket);
                }
                supervisor.remember_checks(ticket);
                supervisor.check_codex_login();
                supervisor.ask_codex_later(&CODEX_AGAIN);
            }
        });
        *lock_recovering(&self.check_task) = Some(task);
    }

    /// Stop the background checks and the programs they started.
    pub(super) async fn stop_app_checks(&self) {
        for task in [&self.check_task, &self.codex_again] {
            let task = lock_recovering(task).take();
            if let Some(task) = task {
                task.abort();
                let _ = task.await;
            }
        }
    }

    /// Wait until `id` has been asked about itself once. Returns at once for
    /// an App this machine has run before; a first run is where it can take a
    /// moment.
    pub(crate) async fn app_confirmed(&self, id: &str) {
        if self.app_unconfirmed(id) {
            if let Some(want) = lock_recovering(&self.check_wanted).as_ref() {
                let _ = want.send(id.to_string());
            }
        }
        let mut checking = self.checking.subscribe();
        let confirmed = async {
            loop {
                let running = *checking.borrow_and_update();
                if !running || !self.app_unconfirmed(id) || checking.changed().await.is_err() {
                    return;
                }
            }
        };
        let _ = tokio::time::timeout(CONFIRM_BOUND, confirmed).await;
    }

    /// [`Self::app_confirmed`] for a user about to use this App: Freehand is
    /// then worth starting WSL for, and a daemon that is leaving says so
    /// instead of starting something it would not stop.
    pub(crate) async fn app_needed(&self, id: &str) -> Result<(), SupervisorError> {
        self.app_confirmed(id).await;
        if id == crate::freehand::ID && self.app_unconfirmed(id) && !self.is_leaving() {
            self.check_again(true).await;
        }
        if self.is_leaving() {
            return Err(SupervisorError::Conflict(
                "RMA is closing. Open it again to go on.".into(),
            ));
        }
        Ok(())
    }

    fn app_unconfirmed(&self, id: &str) -> bool {
        self.registry.read().expect("registry lock").unconfirmed(id)
    }

    /// Stop offering an App whose files are gone. A check that began before
    /// this still believes in them, so its answer does not bring it back.
    pub(super) fn evict_app(&self, id: &str) {
        let mut registry = self.registry.write().expect("registry lock");
        let began = self.check_tickets.load(AtomicOrdering::SeqCst);
        lock_recovering(&self.evicted).push((began, id.to_string()));
        registry.mark_unavailable(id);
    }

    /// A place in the order checks began. Taken before anything is read, so a
    /// check that saw an older machine never replaces one that saw a newer.
    fn check_ticket(&self) -> u64 {
        self.check_tickets.fetch_add(1, AtomicOrdering::SeqCst) + 1
    }

    /// Put `fresh` in, unless a check that began later is there already.
    fn put_registry(&self, mut fresh: HarnessRegistry, ticket: u64) -> bool {
        fresh.stamp = ticket;
        // What the console shows: the rows, and whether Pi has its Node.js.
        let shown = |registry: &HarnessRegistry| {
            (
                serde_json::to_value(registry.harnesses()).ok(),
                registry.node_ready(),
            )
        };
        let changed = {
            let mut registry = self.registry.write().expect("registry lock");
            if registry.stamp > ticket {
                return false;
            }
            {
                let mut evicted = lock_recovering(&self.evicted);
                evicted.retain(|(began, _)| *began >= ticket);
                for (_, id) in evicted.iter() {
                    fresh.mark_unavailable(id);
                }
            }
            fresh.keep_refused_logins(&registry);
            let changed = shown(&registry) != shown(&fresh);
            *registry = fresh;
            changed
        };
        // Wakes whoever waits for an App, without changing the value.
        self.checking.send_modify(|_| {});
        if changed {
            self.bump_workspace_rev();
        }
        true
    }

    fn remember_checks(&self, ticket: u64) {
        if self.registry.read().expect("registry lock").stamp == ticket {
            self.save_checks();
        }
    }

    /// Keep what the Apps said for the next start.
    pub(super) fn save_checks(&self) {
        let checks = self
            .registry
            .read()
            .expect("registry lock")
            .checks()
            .clone();
        let data_dir = self.with_store(|store| store.dir().to_path_buf());
        if let Err(err) = checks.remember(&data_dir) {
            eprintln!("openremote-daemon: could not keep what the Apps said: {err}");
        }
    }

    /// Ask every App again now and wait for the answers: something on this
    /// machine changed what they would say.
    pub(super) async fn swap_in_fresh_registry(&self) {
        self.check_again(false).await;
    }

    /// A chat found the App's own sign-in over. The next check asks again.
    pub(super) fn app_signed_out(&self, id: &str) {
        let mut registry = self.registry.write().expect("registry lock");
        registry.mark_signed_out(id);
        drop(registry);
        self.bump_workspace_rev();
    }

    /// Notice an App that was installed, or put back, outside RMA. The console
    /// asks what is here every few seconds, and that is when this looks.
    pub(crate) fn look_for_new_apps(self: &Arc<Self>) {
        // A daemon that was given its Apps (a phone's has none) keeps them.
        if lock_recovering(&self.check_wanted).is_none() {
            return;
        }
        {
            let mut look = lock_recovering(&self.app_look);
            if look.at.is_some_and(|at| at.elapsed() < LOOK_EVERY) {
                return;
            }
            look.at = Some(Instant::now());
        }
        if *self.checking.borrow() || self.is_leaving() {
            return;
        }
        let this = Arc::clone(self);
        tokio::spawn(async move {
            if let Some(path) = openremote_machine::user_path().await {
                openremote_harness::paths::also_search(&path);
            }
            let looking = Arc::clone(&this);
            let new = tokio::task::spawn_blocking(move || looking.apps_not_offered())
                .await
                .unwrap_or_default();
            let ask = {
                let mut look = lock_recovering(&this.app_look);
                let ask = new.iter().any(|id| !look.seen.contains(id));
                look.seen = new;
                ask
            };
            if ask {
                this.swap_in_fresh_registry().await;
            }
        });
    }

    /// The Apps whose programs are on this machine and that RMA does not
    /// offer.
    fn apps_not_offered(&self) -> Vec<String> {
        let (found, known) = self.look();
        let offered: Vec<openremote_core::Harness> = self
            .harnesses()
            .into_iter()
            .filter(|row| row.available)
            .collect();
        // Codex changes places without RMA: the ChatGPT app's own is used as
        // soon as the app is there, moves with each update of the app, and
        // leaves with it.
        let still_there = |now: &openremote_core::Harness| {
            offered.iter().any(|row| {
                let in_app = |row: &openremote_core::Harness| {
                    row.path.as_deref().is_some_and(|path| {
                        openremote_codex::from_desktop_app(std::path::Path::new(path))
                    })
                };
                let moved = now.path != row.path && (in_app(now) || in_app(row));
                row.id == now.id && !moved
            })
        };
        HarnessRegistry::build(&found, &known)
            .harnesses()
            .iter()
            .filter(|row| row.available && !still_there(row))
            .map(|row| row.id.clone())
            .collect()
    }

    /// Ask every App about itself again, for a user who changed something
    /// outside RMA.
    pub(crate) async fn check_apps(&self) {
        // What the user changed may be that a Codex can start now.
        openremote_codex::try_all_again();
        self.check_again(false).await;
    }

    async fn check_again(&self, start_wsl: bool) {
        let ticket = self.check_ticket();
        let (mut found, known) = self.look();
        found.start_wsl = start_wsl;
        let mut checks = app_checks::run(&found, known, None, usize::MAX, None, |_| {}).await;
        app_checks::leave_refused_codex(&mut found, &mut checks).await;
        let fresh = HarnessRegistry::build(&found, &checks);
        if self.put_registry(fresh, ticket) {
            self.remember_checks(ticket);
            self.check_codex_login();
            self.ask_codex_later(&CODEX_AGAIN);
        }
    }

    /// Go over to the Codex the user just chose. Only that one is asked while
    /// they wait. The other Apps follow behind them: a check that this cut
    /// short may not have got to those.
    pub(super) async fn change_codex(&self) {
        // The other one may have been given up as well, and can be tried anew.
        openremote_codex::try_all_again();
        let ticket = self.check_ticket();
        let (mut found, mut checks) = self.look();
        app_checks::ask_codex(&found, &mut checks).await;
        app_checks::leave_refused_codex(&mut found, &mut checks).await;
        if self.put_registry(HarnessRegistry::build(&found, &checks), ticket) {
            self.remember_checks(ticket);
        }
        if let Some(supervisor) = self.this.upgrade() {
            if !supervisor.is_leaving() {
                tokio::spawn(async move { supervisor.check_again(false).await });
            }
        }
    }

    /// Ask a Codex that gave no answer again, behind the user, until it has.
    /// The check that just ended replaces an earlier one's plan to do so.
    fn ask_codex_later(&self, waits: &'static [Duration]) {
        let mut again = lock_recovering(&self.codex_again);
        if let Some(earlier) = again.take() {
            earlier.abort();
        }
        if self.is_leaving() || !self.codex_is_silent() {
            return;
        }
        let this = self.this.clone();
        *again = Some(tokio::spawn(async move {
            for wait in waits {
                tokio::time::sleep(*wait).await;
                let Some(supervisor) = this.upgrade() else {
                    return;
                };
                if supervisor.is_leaving() || !supervisor.codex_is_silent() {
                    return;
                }
                let stamp = supervisor.registry.read().expect("registry lock").stamp;
                let (found, _) = supervisor.look();
                if !found.codex.is_available() {
                    return;
                }
                let facts = app_checks::ask_codex_alone(&found).await;
                if supervisor.put_codex_answer(&found, facts, stamp) {
                    supervisor.remember_checks(stamp);
                }
            }
        }));
    }

    fn codex_is_silent(&self) -> bool {
        self.registry
            .read()
            .expect("registry lock")
            .codex_is_silent()
    }

    /// Add what Codex alone said to the check it was missing from. A check
    /// that ended meanwhile knows more, and one still running is not outdated
    /// by this.
    fn put_codex_answer(&self, found: &Found, facts: app_checks::AppFacts, stamp: u64) -> bool {
        let mut checks = {
            let registry = self.registry.read().expect("registry lock");
            if registry.stamp != stamp {
                return false;
            }
            registry.checks().clone()
        };
        checks.learn_codex(facts);
        self.put_registry(HarnessRegistry::build(found, &checks), stamp)
    }

    /// What is on this machine now, and what the Apps last said.
    pub(super) fn look(&self) -> (Found, Checks) {
        let plugins = self.plugin_harnesses();
        let data_dir = self.with_store(|store| store.dir().to_path_buf());
        let acp = match crate::registry::load_acp_harnesses(&data_dir) {
            Ok(list) => list,
            Err(err) => {
                eprintln!("warning: ignoring invalid acp-harnesses.json during reprobe: {err}");
                Vec::new()
            }
        };
        let (overrides, known) = {
            let registry = self.registry.read().expect("registry lock");
            (registry.overrides().clone(), registry.checks().clone())
        };
        let codex = self.codex_choice.get();
        (Found::look(&overrides, &plugins, &acp, codex), known)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn supervisor() -> (tempfile::TempDir, Arc<Supervisor>) {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(StdMutex::new(Store::open(dir.path().into()).unwrap()));
        (dir, Supervisor::new(store, HarnessRegistry::none()))
    }

    fn version(supervisor: &Supervisor) -> Option<String> {
        supervisor.harness_version("claude")
    }

    #[tokio::test]
    async fn a_check_that_began_earlier_never_replaces_a_later_one() {
        let (_dir, supervisor) = supervisor();
        let startup = supervisor.check_ticket();
        let install = supervisor.check_ticket();
        assert!(supervisor.put_registry(HarnessRegistry::found("claude", Some("2.0.0")), install));
        assert!(!supervisor.put_registry(HarnessRegistry::found("claude", Some("1.0.0")), startup));
        assert_eq!(version(&supervisor).as_deref(), Some("2.0.0"));
        // The same check goes on adding what it learns.
        assert!(supervisor.put_registry(HarnessRegistry::found("claude", Some("2.0.1")), install));
        assert_eq!(version(&supervisor).as_deref(), Some("2.0.1"));
    }

    #[tokio::test]
    async fn a_check_from_before_an_eviction_does_not_bring_the_app_back() {
        let (_dir, supervisor) = supervisor();
        let offered = || {
            let rows = supervisor.harnesses();
            rows.iter().any(|h| h.id == "claude" && h.available)
        };
        let there = || HarnessRegistry::found("claude", Some("2.0.0")).offered_for_test();
        let startup = supervisor.check_ticket();
        supervisor.put_registry(there(), startup);
        assert!(offered());
        supervisor.evict_app("claude");
        assert!(!offered());
        supervisor.put_registry(there(), startup);
        assert!(!offered());
        // Looked for again afterwards, and there.
        let later = supervisor.check_ticket();
        supervisor.put_registry(there(), later);
        assert!(offered());
    }

    /// A Codex that is a file and nothing more, and its silence.
    fn silent_codex(dir: &tempfile::TempDir) -> (Found, app_checks::AppFacts) {
        let program = dir.path().join("codex-file");
        std::fs::write(&program, b"").unwrap();
        let facts = app_checks::AppFacts {
            program: program.display().to_string(),
            asked: true,
            ..Default::default()
        };
        let overrides = std::collections::HashMap::from([("codex".to_string(), program)]);
        let mut found = Found::look(&overrides, &[], &[], None);
        // As if it had been found, not given.
        found.overrides.clear();
        (found, facts)
    }

    #[tokio::test]
    async fn a_late_codex_answer_joins_its_own_check_and_no_newer_one() {
        let (dir, supervisor) = supervisor();
        let (found, silence) = silent_codex(&dir);
        let first = supervisor.check_ticket();
        let mut checks = Checks::default();
        checks.learn_codex(silence.clone());
        supervisor.put_registry(HarnessRegistry::build(&found, &checks), first);
        assert!(supervisor.codex_is_silent());

        let answer = app_checks::AppFacts {
            version: Some("1.0.0".into()),
            accounts: Some(true),
            ..silence.clone()
        };
        // A check that is still running may put its own answers in later.
        let running = supervisor.check_ticket();
        assert!(supervisor.put_codex_answer(&found, answer.clone(), first));
        assert!(!supervisor.codex_is_silent());
        assert!(supervisor.put_registry(HarnessRegistry::build(&found, &checks), running));
        // The answer to the earlier one says nothing about this one.
        assert!(!supervisor.put_codex_answer(&found, answer, first));
        assert!(supervisor.codex_is_silent());
    }

    #[tokio::test]
    async fn codex_is_asked_again_only_while_it_is_silent_and_rma_stays() {
        const NEVER: [Duration; 1] = [Duration::from_secs(3600)];
        let (dir, supervisor) = supervisor();
        let planned = || lock_recovering(&supervisor.codex_again).is_some();
        supervisor.ask_codex_later(&NEVER);
        assert!(!planned(), "nobody asked it yet");

        let (found, silence) = silent_codex(&dir);
        let mut checks = Checks::default();
        checks.learn_codex(silence.clone());
        let ticket = supervisor.check_ticket();
        supervisor.put_registry(HarnessRegistry::build(&found, &checks), ticket);
        supervisor.ask_codex_later(&NEVER);
        assert!(planned());

        let answer = app_checks::AppFacts {
            version: Some("1.0.0".into()),
            accounts: Some(false),
            ..silence.clone()
        };
        assert!(supervisor.put_codex_answer(&found, answer, ticket));
        supervisor.ask_codex_later(&NEVER);
        assert!(!planned(), "a no is an answer");

        let ticket = supervisor.check_ticket();
        supervisor.put_registry(HarnessRegistry::build(&found, &checks), ticket);
        supervisor.ask_codex_later(&NEVER);
        assert!(planned());
        supervisor.shutdown_all().await;
        assert!(!planned());
        supervisor.ask_codex_later(&NEVER);
        assert!(!planned());
    }

    #[tokio::test]
    async fn a_daemon_that_is_leaving_starts_nothing() {
        let (_dir, supervisor) = supervisor();
        assert!(supervisor.app_needed("claude").await.is_ok());
        supervisor.shutdown_all().await;
        assert!(supervisor.app_needed("claude").await.is_err());
    }

    #[tokio::test]
    async fn only_a_changed_row_tells_the_console() {
        let (_dir, supervisor) = supervisor();
        let ticket = supervisor.check_ticket();
        let rev = || supervisor.workspace_rev.load(AtomicOrdering::SeqCst);
        supervisor.put_registry(HarnessRegistry::found("claude", Some("2.0.0")), ticket);
        let after_first = rev();
        supervisor.put_registry(HarnessRegistry::found("claude", Some("2.0.0")), ticket);
        assert_eq!(rev(), after_first);
        supervisor.put_registry(HarnessRegistry::found("claude", Some("2.0.1")), ticket);
        assert!(rev() > after_first);
    }

    #[tokio::test]
    async fn a_chat_waits_for_an_unconfirmed_app_only_while_checks_run() {
        let (_dir, supervisor) = supervisor();
        let unconfirmed = HarnessRegistry::found("sample", None).unconfirmed_for_test("sample");
        supervisor.put_registry(unconfirmed, supervisor.check_ticket());
        // Nothing is checking, so nothing is waited for.
        supervisor.app_confirmed("sample").await;

        supervisor.checking.send_replace(true);
        // Another App never waits for this one.
        supervisor.app_confirmed("claude").await;
        let waiting = {
            let supervisor = Arc::clone(&supervisor);
            tokio::spawn(async move { supervisor.app_confirmed("sample").await })
        };
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!waiting.is_finished());
        let ticket = supervisor.check_ticket();
        supervisor.put_registry(HarnessRegistry::found("sample", Some("1.0.0")), ticket);
        tokio::time::timeout(Duration::from_secs(5), waiting)
            .await
            .expect("the answer ends the wait")
            .unwrap();
    }
}

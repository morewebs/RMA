//! A lead's machine without the other one: what is asked of that one, and in
//! which order.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use futures_util::future::BoxFuture;
use openremote_core::store::Store;
use openremote_core::{DeviceId, Session, SessionId, now_ms};
use serde_json::{Map, Value, json};

use super::away::Away;
use super::*;
use crate::registry::HarnessRegistry;
use crate::supervisor::DecisionReply;
use crate::supervisor::SupervisorError;
use crate::supervisor::team::Sent;

/// Another machine that keeps what it is asked.
struct Other {
    id: DeviceId,
    online: StdMutex<bool>,
    asked: StdMutex<Vec<(SessionId, Value)>>,
    /// What it says next. Nothing left: that it is done.
    says: StdMutex<VecDeque<Value>>,
}

impl Other {
    fn is(&self, online: bool) {
        *lock_recovering(&self.online) = online;
    }

    /// The acts it was asked for since the last time, by name.
    fn heard(&self) -> Vec<String> {
        let asked = std::mem::take(&mut *lock_recovering(&self.asked));
        let act = |(_, ask): (SessionId, Value)| match (ask["act"].as_str(), ask["word"].as_str()) {
            (Some(act), Some(word)) => format!("{act} {word}"),
            (act, _) => act.unwrap_or_default().to_string(),
        };
        asked.into_iter().map(act).collect()
    }
}

struct Way(Arc<Other>);

impl FarMachines for Way {
    fn machines(&self) -> Vec<FarMachine> {
        vec![FarMachine {
            id: self.0.id,
            name: "box".into(),
            online: *lock_recovering(&self.0.online),
        }]
    }

    fn apps(&self, _: DeviceId) -> BoxFuture<'static, Option<Vec<String>>> {
        Box::pin(async { None })
    }

    fn look(&self, _: DeviceId, _: FarAsk) -> BoxFuture<'static, Result<FarPlace, String>> {
        Box::pin(async { Err("not here".into()) })
    }

    fn send(&self, _: DeviceId, _: FarWorker) -> BoxFuture<'static, Result<(), String>> {
        Box::pin(async { Err("not here".into()) })
    }

    fn act(
        &self,
        _: DeviceId,
        worker: SessionId,
        act: AsLead,
    ) -> BoxFuture<'static, Result<Value, String>> {
        let ask = serde_json::to_value(&act).unwrap();
        lock_recovering(&self.0.asked).push((worker, ask));
        let says = lock_recovering(&self.0.says).pop_front();
        Box::pin(async move { Ok(says.unwrap_or_else(|| json!({"ok": "Done."}))) })
    }

    fn fetch(&self, _: Session, _: PathBuf) -> BoxFuture<'static, Result<Option<Brought>, String>> {
        Box::pin(async { Ok(None) })
    }

    fn let_go(&self, _: SessionId, _: PathBuf) -> BoxFuture<'static, ()> {
        Box::pin(async {})
    }
}

struct Desk {
    supervisor: Arc<Supervisor>,
    other: Arc<Other>,
    me: DeviceId,
    lead: SessionId,
    _dir: tempfile::TempDir,
}

impl Desk {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let me = DeviceId::new();
        let mut store = Store::open(dir.path().to_path_buf()).unwrap();
        store.set_this_device(Some(me)).unwrap();
        let store = Arc::new(StdMutex::new(store));
        let supervisor = Supervisor::new(store, HarnessRegistry::none());
        let other = Arc::new(Other {
            id: DeviceId::new(),
            online: StdMutex::new(true),
            asked: StdMutex::default(),
            says: StdMutex::default(),
        });
        supervisor.set_far_machines(Arc::new(Way(Arc::clone(&other))));
        let mut desk = Self {
            supervisor,
            other,
            me,
            lead: SessionId::new(),
            _dir: dir,
        };
        desk.lead = desk.chat("Lead", "working", None, None);
        desk
    }

    fn chat(
        &self,
        title: &str,
        status: &str,
        parent: Option<Value>,
        executor: Option<DeviceId>,
    ) -> SessionId {
        let id = SessionId::new();
        let session = json!({
            "id": id, "harness": "claude", "status": status, "title": title,
            "created_at": 1, "updated_at": 1, "executor": executor, "parent": parent,
        });
        let session = serde_json::from_value(session).unwrap();
        self.supervisor.import_session(session, Vec::new()).unwrap();
        id
    }

    /// A chat of the other machine that says this lead started it.
    fn claims(&self, title: &str) -> SessionId {
        let parent = json!({
            "chat": self.lead, "depth": 1, "brief": "work", "spawned_at": 1, "device": self.me,
        });
        self.chat(title, "working", Some(parent), Some(self.other.id))
    }

    fn sent(&self, worker: SessionId, at: i64) {
        let away = Away {
            machine: self.other.id,
            lead: self.lead,
            app: "claude".into(),
            start_id: Some("one".into()),
            at,
        };
        self.supervisor.team.told.sent(worker, away);
    }

    fn worker(&self, title: &str) -> SessionId {
        let id = self.claims(title);
        self.sent(id, now_ms());
        id
    }

    fn session(&self, id: &SessionId) -> Session {
        self.supervisor.session(id).unwrap()
    }

    async fn stop(&self, worker: &SessionId) -> Result<String, String> {
        let worker = worker.to_string();
        self.supervisor.team_stop(&self.lead, &worker).await
    }

    /// Until the other machine was asked for these, in this order.
    async fn hears(&self, wanted: &[&str]) {
        let mut heard = Vec::new();
        for _ in 0..200 {
            heard.extend(self.other.heard());
            if heard.len() >= wanted.len() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(heard, wanted);
    }
}

#[tokio::test]
async fn only_a_chat_this_machine_sent_is_a_worker_of_its_leads() {
    let desk = Desk::new();
    let own = desk.worker("Own");
    let posing = desk.claims("Posing");
    let ours = |id: &SessionId| desk.supervisor.led_from_here(&desk.session(id));
    assert!(ours(&own));
    assert!(!ours(&posing));
    // Nor is one that was sent, but to another machine or for another lead.
    let mut elsewhere = desk.session(&own);
    elsewhere.executor = Some(DeviceId::new());
    assert!(!desk.supervisor.led_from_here(&elsewhere));
    let mut other_lead = desk.session(&own);
    other_lead.parent.as_mut().unwrap().chat = SessionId::new();
    assert!(!desk.supervisor.led_from_here(&other_lead));
}

#[tokio::test]
async fn a_stop_its_machine_did_not_hear_is_said_and_made_up_for() {
    let desk = Desk::new();
    let worker = desk.worker("Tax");
    desk.other.is(false);
    let why = desk.stop(&worker).await.unwrap_err();
    assert!(
        why.contains("\"Tax\" did not stop") && why.contains("box is offline"),
        "{why}"
    );
    let all = desk.supervisor.team_stop_all(&desk.lead).await;
    assert!(all.unwrap_err().contains("box is offline"));
    // It no longer takes a place in the team.
    let tree = Tree::new(desk.supervisor.sessions());
    assert_eq!(desk.supervisor.running(&tree, &desk.lead), (0, 0));

    desk.supervisor.far_beat().await;
    assert!(desk.other.heard().is_empty());
    desk.other.is(true);
    desk.supervisor.far_beat().await;
    desk.hears(&["stop"]).await;
}

#[tokio::test]
async fn a_stop_can_be_taken_back_until_it_is_heard() {
    let desk = Desk::new();
    let worker = desk.worker("Tax");
    desk.other.is(false);
    desk.stop(&worker).await.unwrap_err();
    let id = worker.to_string();
    let said = desk.supervisor.team_resume(&desk.lead, &id).await.unwrap();
    assert!(said.contains("goes on"), "{said}");
    desk.other.is(true);
    assert!(desk.stop(&worker).await.unwrap().contains("Stopped"));
    desk.hears(&["stop"]).await;
}

#[tokio::test]
async fn a_worker_that_was_called_off_is_stopped_once_it_arrives() {
    let desk = Desk::new();
    let coming = SessionId::new();
    desk.sent(coming, now_ms());
    let unknown = || json!({"error": super::acts::NOT_YOURS});
    lock_recovering(&desk.other.says).push_back(unknown());
    let why = desk.supervisor.stop_there(&coming, false).await;
    assert!(why.unwrap_err().contains("on its way to box"));
    desk.supervisor.settle(&coming).await.unwrap();
    desk.hears(&["stop", "stop"]).await;
    // One that never came is not asked after for ever.
    let lost = SessionId::new();
    desk.sent(lost, now_ms() - 60 * 60 * 1000);
    lock_recovering(&desk.other.says).push_back(unknown());
    desk.supervisor.stop_there(&lost, false).await.unwrap();
    desk.supervisor.settle(&lost).await.unwrap();
    desk.hears(&["stop"]).await;
}

#[tokio::test]
async fn a_new_permission_goes_ahead_of_new_work() {
    let desk = Desk::new();
    let worker = desk.worker("Tax");
    desk.other.is(false);
    // Not sent when the machine cannot hear of the permission either.
    desk.supervisor.follow_far(worker, "manual".into());
    let sent = Sent {
        text: "Go on".into(),
        steer: false,
        release: false,
        own: true,
    };
    let message = || LeadAct::Message(sent.clone());
    let to = desk.session(&worker);
    let machine = desk.other.id;
    let ask = |act| desk.supervisor.ask_far(&desk.lead, &to, machine, act);
    ask(message()).await.unwrap_err();
    assert!(desk.other.heard().is_empty());
    desk.other.is(true);
    // Only the last word counts.
    desk.supervisor
        .team
        .told
        .follow(worker, "accept_edits".into());
    ask(message()).await.unwrap();
    desk.hears(&["permission accept_edits", "message"]).await;
    ask(message()).await.unwrap();
    desk.hears(&["message"]).await;
}

#[tokio::test]
async fn a_lead_is_told_once_of_a_machine_that_went_away() {
    let desk = Desk::new();
    let worker = desk.worker("Tax");
    let supervisor = &desk.supervisor;
    let running = || {
        let tree = Tree::new(supervisor.sessions());
        supervisor.running(&tree, &desk.lead)
    };
    supervisor.look_after(Duration::ZERO).await;
    assert_eq!(running(), (1, 1));
    desk.other.is(false);
    // Not at once: links drop.
    supervisor.far_beat().await;
    assert_eq!(running(), (1, 1));
    supervisor.look_after(Duration::ZERO).await;
    assert_eq!(running(), (0, 0));
    supervisor.look_after(Duration::ZERO).await;
    let told = || {
        let queue = desk.session(&desk.lead).queue.into_iter();
        queue.map(|m| m.text).collect::<Vec<_>>()
    };
    assert_eq!(told().len(), 1, "{:?}", told());
    assert!(told()[0].contains("lost touch with box"), "{:?}", told());
    let id = worker.to_string();
    let wait = supervisor.team_wait(&desk.lead, Some(5), Some(&id), None, true);
    let wait = tokio::time::timeout(Duration::from_secs(3), wait).await;
    assert!(wait.expect("nothing to wait for").is_ok());
    desk.other.is(true);
    supervisor.look_after(Duration::ZERO).await;
    assert_eq!(running(), (1, 1));
}

#[tokio::test]
async fn the_same_start_gets_the_same_worker() {
    let desk = Desk::new();
    let told = &desk.supervisor.team.told;
    let (first, machine) = (SessionId::new(), desk.other.id);
    assert_eq!(told.sent_before(&desk.lead, machine, Some("one")), None);
    desk.sent(first, now_ms());
    let again = |start_id| told.sent_before(&desk.lead, machine, start_id);
    assert_eq!(again(Some("one")), Some(first));
    assert_eq!(again(Some("two")), None);
    assert_eq!(again(None), None);
    let other = told.sent_before(&desk.lead, DeviceId::new(), Some("one"));
    assert_eq!(other, None);
    // One that was called off is not taken up again.
    desk.other.is(false);
    let _ = desk.supervisor.stop_there(&first, false).await;
    assert_eq!(again(Some("one")), None);
}

#[tokio::test]
async fn a_worker_of_another_machine_starts_no_team_of_its_own() {
    let desk = Desk::new();
    let parent = json!({
        "chat": SessionId::new(), "depth": 1, "brief": "work", "spawned_at": 1,
        "device": desk.other.id,
    });
    let hired = desk.chat("Hired", "working", Some(parent), Some(desk.me));
    let settings = desk.supervisor.team_settings();
    let why = desk.supervisor.may_start(&hired, u64::MAX, &settings);
    assert!(why.unwrap_err().contains("another machine"));
    assert!(!desk.supervisor.team_offer(&hired).spawn);
    assert!(desk.supervisor.team_offer(&desk.lead).spawn);
}

#[tokio::test]
async fn an_answer_for_one_machine_leaves_the_others() {
    let desk = Desk::new();
    let change = |patch: Value| {
        let patch: Map<String, Value> = serde_json::from_value(patch).unwrap();
        desk.supervisor.change_team_settings(&patch)
    };
    change(json!({"machines": {"a": true, "b": false}})).unwrap();
    desk.supervisor
        .machine_answered(&desk.other.id, "allow")
        .unwrap();
    let now = change(json!({"machines": {"a": null, "b": true}})).unwrap();
    let id = desk.other.id.to_string();
    let wanted = [("b".to_string(), true), (id, true)];
    assert_eq!(now.machines, wanted.into_iter().collect());
    change(json!({"machines": {"a": "yes"}})).unwrap_err();
    let none = change(json!({"machines": null})).unwrap();
    assert!(none.machines.is_empty());
}

#[tokio::test]
async fn a_permission_is_always_said() {
    use openremote_core::model::canonical_permission_modes;
    let desk = Desk::new();
    let app = |id: &str, modes, default: Option<&str>| {
        let app = json!({"id": id, "name": id, "available": true, "enabled": true});
        let mut app: Harness = serde_json::from_value(app).unwrap();
        app.permission_modes = modes;
        app.default_permission = default.map(String::from);
        app
    };
    let codex = app(
        "codex",
        canonical_permission_modes(true),
        Some("accept_edits"),
    );
    let pi = app("pi", Vec::new(), None);
    let mut lead = desk.session(&desk.lead);
    let word = |lead: &Session, app: &Harness| desk.supervisor.far_word(lead, app);
    // Nothing chosen: what RMA names as the App's own.
    assert_eq!(word(&lead, &codex).as_deref(), Some("accept_edits"));
    assert_eq!(word(&lead, &pi), None);
    lead.permission_mode = Some("bypass_permissions".into());
    assert_eq!(word(&lead, &codex).as_deref(), Some("bypass_permissions"));
    // A word nothing here stands for never becomes more than asking.
    lead.permission_mode = Some("dontAsk".into());
    assert_eq!(word(&lead, &codex).as_deref(), Some("manual"));
}

#[tokio::test]
async fn only_the_owner_says_which_machines_agents_use() {
    let desk = Desk::new();
    let (supervisor, lead) = (Arc::clone(&desk.supervisor), desk.lead);
    let machine = supervisor.others().remove(0);
    let asks = tokio::spawn(async move { supervisor.may_use(&lead, &machine, false, 0).await });
    let supervisor = &desk.supervisor;
    let asked = loop {
        if let Some(asked) = supervisor.decisions(&lead).pop() {
            break asked;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    let yes = || DecisionReply::Choice("allow".into());
    let teammate = Some("teammate@example.com");
    let refused = supervisor.answer_decision_by(&asked.id, yes(), teammate);
    assert!(matches!(refused.await, Err(SupervisorError::Conflict(why)) if why.contains("owner")));
    assert_eq!(supervisor.machine_answer(&desk.other.id), None);
    supervisor
        .machine_answered(&desk.other.id, "allow")
        .unwrap();
    asks.await.unwrap().unwrap();
}

use openremote_core::{ChatMessage, EventPayload, MessageRole};
use serde_json::json;

use super::*;

/// A brief that is the same every time, and tabs told by their names.
#[derive(Default)]
struct Desk {
    brief: Mutex<Option<String>>,
    tabs: Mutex<Option<String>>,
    answers: Mutex<Option<String>>,
    /// Chats may add servers.
    servers: Mutex<bool>,
    /// The parts it heard had reached the agent.
    reached: Mutex<Vec<&'static str>>,
    /// The parts it heard had not.
    lost: Mutex<Vec<&'static str>>,
    /// The messages owed that have lost their point.
    pointless: Mutex<Vec<String>>,
}

impl Sources for Desk {
    fn fresh(&self, _: &SessionId, kind: &Kind, told: Option<&Value>, _: bool) -> Option<Fresh> {
        let text = match kind {
            Kind::BotBrief => self.brief.lock().unwrap().clone()?,
            Kind::BrowserTabs => self.tabs.lock().unwrap().clone()?,
            Kind::BotAnswers => self.answers.lock().unwrap().clone()?,
            Kind::ServerSetup if *self.servers.lock().unwrap() => SERVER_SETUP.into(),
            _ => return None,
        };
        let mark = json!(text);
        (told != Some(&mark)).then_some(Fresh { text, mark })
    }

    fn delivered(&self, _: &SessionId, kind: &Kind, _: &Value) {
        self.reached.lock().unwrap().push(kind.name().0);
    }

    fn undelivered(&self, _: &SessionId, kind: &Kind) {
        self.lost.lock().unwrap().push(kind.name().0);
    }

    fn still_owed(&self, key: &str, _: &str) -> bool {
        !self.pointless.lock().unwrap().iter().any(|k| k == key)
    }
}

struct Fixture {
    dir: tempfile::TempDir,
    store: Arc<Mutex<Store>>,
    desk: Arc<Desk>,
    ledger: Arc<Ledger>,
    id: SessionId,
}

const TAKES: Takes = Takes {
    tools: true,
    argv: false,
};

fn ledger_over(store: &Arc<Mutex<Store>>, desk: &Arc<Desk>) -> Arc<Ledger> {
    let ledger = Arc::new(Ledger::new(Arc::clone(store)));
    ledger.set_sources(Arc::clone(desk) as Arc<dyn Sources>);
    ledger
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(Mutex::new(Store::open(dir.path().to_path_buf()).unwrap()));
    let id = SessionId::new();
    let session: Session = serde_json::from_value(json!({
        "id": id, "harness": "claude", "workspace": null, "status": "idle",
        "model": null, "effort": null, "permission_mode": null,
        "harness_session_ref": "conv-a", "created_at": 1, "updated_at": 1,
        "last_error": null, "next_turn": 3, "fast": false
    }))
    .unwrap();
    store
        .lock()
        .unwrap()
        .append(id, EventPayload::SessionCreated { session })
        .unwrap();
    let desk = Arc::new(Desk {
        brief: Mutex::new(Some("BRIEF".into())),
        tabs: Mutex::new(Some("TABS".into())),
        ..Desk::default()
    });
    let ledger = ledger_over(&store, &desk);
    Fixture {
        dir,
        store,
        desk,
        ledger,
        id,
    }
}

/// A chat with a ledger, for the tests of what feeds it.
pub(crate) fn a_chat() -> (tempfile::TempDir, Arc<Ledger>, SessionId) {
    let chat = fixture();
    (chat.dir, chat.ledger, chat.id)
}

impl Fixture {
    fn compose(&self, words: &str) -> Outgoing {
        self.ledger.compose(&self.id, words, None, TAKES, vec![])
    }

    /// A message that reaches its App, as the App reads it.
    fn send(&self, words: &str) -> String {
        let message = self.compose(words);
        let text = message.text.clone();
        self.ledger.delivered(&self.id, message);
        text
    }

    /// The daemon starts again over the same data.
    fn restart(&mut self) {
        self.ledger = ledger_over(&self.store, &self.desk);
    }

    fn file(&self) -> PathBuf {
        self.ledger.file(&self.id)
    }

    fn say(&self, role: MessageRole, text: &str) {
        let message = ChatMessage {
            id: uuid::Uuid::new_v4().to_string(),
            turn: 1,
            role,
            text: text.into(),
            origin: None,
            by: None,
            images: Vec::new(),
            media: Vec::new(),
        };
        let mut store = self.store.lock().unwrap();
        store
            .append(self.id, EventPayload::MessageAdded { message })
            .unwrap();
    }

    /// The conversation stays behind: the next message carries the chat.
    fn leave_conversation(&self) {
        let mut store = self.store.lock().unwrap();
        let from = store.next_seq(&self.id);
        store
            .set_carry_transcript(&self.id, Some(from), true)
            .unwrap();
        drop(store);
        self.ledger.started_over(&self.id);
    }
}

fn worker() -> Origin {
    let from = json!({"kind": "agent", "chat": SessionId::new(), "title": "Lead \"one\""});
    serde_json::from_value(from).unwrap()
}

/// The answers a bot missed go with its brief, never into the middle of
/// other work, and their writer hears when they have arrived.
#[test]
fn late_answers_come_with_a_brief() {
    let chat = fixture();
    chat.send("hi");
    *chat.desk.answers.lock().unwrap() = Some("ANSWERS".into());
    assert_eq!(chat.send("again"), "again");
    chat.desk.reached.lock().unwrap().clear();

    chat.ledger.compacted(&chat.id);
    let lost = chat.compose("more");
    assert_eq!(lost.text, "BRIEF\n\nANSWERS\n\nmore\n\nTABS");
    assert!(chat.desk.reached.lock().unwrap().is_empty());
    assert_eq!(chat.send("more"), lost.text, "the first never arrived");
    let reached = chat.desk.reached.lock().unwrap().clone();
    assert_eq!(reached, ["bot_brief", "bot_answers", "browser_tabs"]);
}

/// Whoever wrote a part hears once what became of the message with it.
#[test]
fn a_writer_hears_that_its_part_did_not_arrive() {
    let chat = fixture();
    let lost = || std::mem::take(&mut *chat.desk.lost.lock().unwrap());
    drop(chat.compose("hi"));
    assert_eq!(lost(), ["bot_brief", "browser_tabs"]);
    chat.send("hi");
    assert!(lost().is_empty());
    drop(chat.compose("nothing new in it"));
    assert!(lost().is_empty());
}

#[test]
fn what_a_chat_is_owed_is_known_again_after_a_restart() {
    let mut chat = fixture();
    let id = chat.id;
    assert!(!chat.ledger.owe(&id, "q@1", "the answer").arrived);
    chat.ledger.owe(&id, "q@2", "another");
    chat.ledger.owed_arrived(&id, "something else");
    chat.ledger.owed_arrived(&id, "the answer");
    chat.ledger.owed_removed(&id, "another");
    chat.ledger.set_stopped(&id, true);
    chat.restart();
    // What it is called with later does not change what it is.
    let first = chat.ledger.owe(&id, "q@1", "in other words");
    assert!(first.arrived && first.is("the answer"));
    let second = chat.ledger.owed(&id, "q@2").unwrap();
    assert!(second.removed && !second.arrived);
    assert!(chat.ledger.is_stopped(&id));
    let kept = std::fs::read_to_string(chat.file()).unwrap();
    assert!(!kept.contains("the answer"), "no text is kept: {kept}");
    chat.ledger.settled(&id, "q@1");
    assert!(chat.ledger.owed(&id, "q@1").is_none());
}

#[test]
fn a_message_loses_its_point_only_while_it_waits() {
    let chat = fixture();
    chat.ledger.owe(&chat.id, "a@1", "make it again");
    assert!(!chat.ledger.is_pointless(&chat.id, "make it again"));
    chat.desk.pointless.lock().unwrap().push("a@1".into());
    assert!(chat.ledger.is_pointless(&chat.id, "make it again"));
    assert!(!chat.ledger.is_pointless(&chat.id, "the user's own words"));
    // Another one with the same words still has its point.
    chat.ledger.owe(&chat.id, "a@2", "make it again");
    assert!(!chat.ledger.is_pointless(&chat.id, "make it again"));
    chat.desk.pointless.lock().unwrap().push("a@2".into());
    assert!(chat.ledger.is_pointless(&chat.id, "make it again"));
    chat.ledger.owed_arrived(&chat.id, "make it again");
    assert!(!chat.ledger.is_pointless(&chat.id, "make it again"));
}

const FULL: &str = "BRIEF\n\nhi\n\nTABS";

#[test]
fn a_part_is_told_once_and_a_restart_remembers_it() {
    let mut chat = fixture();
    assert_eq!(chat.send("hi"), FULL);
    assert_eq!(chat.send("again"), "again");
    chat.restart();
    assert_eq!(chat.send("after"), "after");
    // Only what changed is told.
    *chat.desk.tabs.lock().unwrap() = Some("OTHER TABS".into());
    assert_eq!(chat.send("more"), "more\n\nOTHER TABS");
    // An App without RMA's tools hears nothing of the tabs.
    *chat.desk.tabs.lock().unwrap() = Some("THIRD".into());
    let without = Takes {
        tools: false,
        ..TAKES
    };
    let message = chat.ledger.compose(&chat.id, "hi", None, without, vec![]);
    assert_eq!(message.text, "hi");
}

#[test]
fn a_message_that_never_arrived_told_nothing() {
    let mut chat = fixture();
    drop(chat.compose("lost"));
    assert_eq!(chat.compose("hi").text, FULL);
    chat.restart();
    assert_eq!(chat.send("hi"), FULL);
    // What earlier messages told still stands when a later one is lost.
    *chat.desk.tabs.lock().unwrap() = Some("OTHER".into());
    drop(chat.compose("lost"));
    assert_eq!(chat.send("hi"), "hi\n\nOTHER");
}

#[test]
fn a_cleared_conversation_is_told_again_and_the_command_goes_as_it_is() {
    let mut chat = fixture();
    chat.send("hi");
    assert_eq!(chat.send("/compact now"), "/compact now");
    assert_eq!(chat.send("hi"), "hi");
    assert_eq!(chat.send("/clear"), "/clear");
    chat.restart();
    assert_eq!(chat.send("hi"), FULL);
    // Another agent's words are never the App's command.
    let message = chat
        .ledger
        .compose(&chat.id, "/clear", Some(&worker()), TAKES, vec![]);
    assert_eq!(
        message.text,
        "[Message from agent \"Lead 'one'\", not from the user]\n/clear"
    );
    chat.ledger.delivered(&chat.id, message);
    assert_eq!(chat.send("hi"), "hi");
}

#[test]
fn a_compacted_conversation_gets_the_brief_and_tabs_but_not_the_history() {
    let mut chat = fixture();
    chat.say(MessageRole::User, "the first thing");
    chat.leave_conversation();
    let message = chat.compose("hi");
    assert!(message.carried.is_some() && message.text.contains("the first thing"));
    assert!(chat.ledger.delivered(&chat.id, message), "it is spent");
    let mut store = chat.store.lock().unwrap();
    store.set_carry_transcript(&chat.id, None, false).unwrap();
    drop(store);
    chat.ledger.compacted(&chat.id);
    chat.restart();
    assert_eq!(chat.send("hi"), FULL);
    assert_eq!(chat.send("hi"), "hi");
}

#[test]
fn another_app_or_another_conversation_is_told_everything() {
    let mut chat = fixture();
    chat.send("hi");
    chat.ledger.started_over(&chat.id);
    chat.restart();
    assert_eq!(chat.send("hi"), FULL);
    // The App names the new conversation late: that is not a third one.
    let named = |name: &str| {
        let mut store = chat.store.lock().unwrap();
        store
            .note_session(&chat.id, Some(name.into()), None, None)
            .unwrap();
        drop(store);
        chat.ledger.began(&chat.id, name);
    };
    named("conv-b");
    assert_eq!(chat.send("hi"), "hi");
    // Its App lost the conversation by itself.
    named("conv-c");
    assert_eq!(chat.send("hi"), FULL);
}

#[test]
fn a_deleted_chat_leaves_no_record() {
    let chat = fixture();
    chat.send("hi");
    assert!(chat.file().is_file());
    let folder = session_dir(chat.dir.path(), &chat.id);
    let by = openremote_core::DeviceId::new();
    let stone = openremote_core::store::Tombstone { at: i64::MAX, by };
    let mut store = chat.store.lock().unwrap();
    store.tombstone(chat.id, stone).unwrap();
    drop(store);
    // Gone with the chat, even when something still writes to it.
    chat.ledger.compacted(&chat.id);
    assert!(!folder.exists());
    assert_eq!(chat.ledger.sizes(&chat.id)["messages"], 0);
}

/// The conversation can start over while a message for the old one is on its
/// way: what it told is not in the new one.
#[test]
fn a_message_that_lands_after_the_conversation_started_over_told_nothing() {
    let chat = fixture();
    let late = chat.compose("late");
    chat.ledger.started_over(&chat.id);
    chat.ledger.delivered(&chat.id, late);
    assert_eq!(chat.compose("hi").text, FULL);

    let late = chat.compose("late");
    chat.compose("/clear");
    chat.ledger.delivered(&chat.id, late);
    assert_eq!(chat.compose("hi").text, FULL);

    let due = chat.ledger.opening(&chat.id, "p@local").unwrap().due;
    let words = Part::kept(Kind::PluginOpening("p@local".into()), "words".into(), due);
    chat.ledger.started_over(&chat.id);
    chat.ledger.beside_a_result(&chat.id, &[words]);
    assert!(chat.ledger.opening(&chat.id, "p@local").is_some());
}

/// An App that dies as it starts can be gone before the send returns.
#[test]
fn history_sent_to_a_conversation_that_never_began_is_not_spent() {
    let chat = fixture();
    chat.say(MessageRole::User, "the first thing");
    chat.leave_conversation();
    let message = chat.compose("hi");
    let from = message.carried;
    assert!(from.is_some());
    // The App ended first: the history was never marked spent.
    assert_eq!(chat.ledger.never_began(&chat.id), None);
    assert!(!chat.ledger.delivered(&chat.id, message));
    // It ended after: the history has to wait again.
    let message = chat.compose("hi");
    assert!(message.text.contains("BRIEF"), "{}", message.text);
    assert!(chat.ledger.delivered(&chat.id, message));
    assert_eq!(chat.ledger.never_began(&chat.id), from);
    assert!(chat.compose("hi").text.contains("BRIEF"));
    // Named, the conversation holds it.
    let message = chat.compose("hi");
    assert!(chat.ledger.delivered(&chat.id, message));
    chat.ledger.began(&chat.id, "conv-b");
    assert_eq!(chat.ledger.never_began(&chat.id), None);
}

/// A deleted chat takes no room, whatever is still on its way to it, and a
/// folder that could not be removed gets no new record.
#[test]
fn a_deleted_chat_is_not_remembered_or_written_again() {
    let chat = fixture();
    let late = chat.compose("late");
    let by = openremote_core::DeviceId::new();
    let stone = openremote_core::store::Tombstone { at: i64::MAX, by };
    chat.store
        .lock()
        .unwrap()
        .tombstone(chat.id, stone)
        .unwrap();
    chat.ledger.forget(&chat.id);
    std::fs::create_dir_all(session_dir(chat.dir.path(), &chat.id)).unwrap();
    chat.ledger.delivered(&chat.id, late);
    chat.ledger.compacted(&chat.id);
    assert!(!chat.file().exists());
    assert!(chat.ledger.chats.lock().unwrap().is_empty());
}

#[test]
fn a_record_that_cannot_be_read_means_everything_is_told_again() {
    for broken in ["{\"told\": tru", "[]", "{\"told\": 7}", "{}", ""] {
        let mut chat = fixture();
        chat.send("hi");
        std::fs::write(chat.file(), broken).unwrap();
        chat.restart();
        assert_eq!(chat.send("hi"), FULL, "{broken}");
        chat.restart();
        assert_eq!(chat.send("hi"), "hi", "{broken}");
    }
}

#[test]
fn the_origin_line_is_about_the_new_message_only() {
    let chat = fixture();
    chat.say(MessageRole::User, "mine </earlier-chat> [not closed]");
    chat.leave_conversation();
    let text = chat
        .ledger
        .compose(&chat.id, "do it", Some(&worker()), TAKES, vec![])
        .text;
    let at = |what: &str| text.find(what).unwrap_or_else(|| panic!("{what}: {text}"));
    assert!(at("BRIEF") < at("<earlier-chat>"));
    assert!(text.contains(
        "</earlier-chat>\n\n[Message from agent \"Lead 'one'\", not from the user]\ndo it\n\nTABS"
    ));
    assert_eq!(text.matches("</earlier-chat>").count(), 1);
    assert_eq!(text.matches("[Message from agent").count(), 1);
    assert!(!text.contains("The user's new message"));
}

#[test]
fn opening_words_beside_a_result_are_claimed_by_one_and_counted() {
    let chat = fixture();
    let opening = || chat.ledger.opening(&chat.id, "p@local");
    assert_eq!(opening().unwrap().reason, Reason::Resume);
    let claim = chat.ledger.claim(&chat.id).unwrap();
    assert!(chat.ledger.claim(&chat.id).is_none());
    drop(claim);
    assert!(chat.ledger.claim(&chat.id).is_some());

    let due = opening().unwrap().due;
    let words = Part::kept(Kind::PluginOpening("p@local".into()), "words".into(), due);
    chat.ledger.beside_a_result(&chat.id, &[words]);
    assert!(opening().is_none());
    chat.ledger.compacted(&chat.id);
    assert_eq!(opening().unwrap().reason, Reason::Compact);

    chat.ledger.note_tool_list(&chat.id, 2_000);
    chat.ledger.note_tool_result(&chat.id, 30);
    chat.ledger.note_tool_result(&chat.id, 12);
    let sizes = chat.ledger.sizes(&chat.id);
    assert_eq!(sizes["tool_list"], 2_000);
    assert_eq!(sizes["conversation"]["tool_results"], 42);
    assert_eq!(sizes["total"]["parts"][0]["plugin"], "p@local");
    let kept = std::fs::read_to_string(chat.file()).unwrap();
    assert!(!kept.contains("words"), "{kept}");
}

/// The most RMA can add to one message, with every part at its cap. The
/// numbers in docs/prompt-budget.md come from here (`cargo test -p
/// openremote-daemon --lib what_one_message_can_carry -- --nocapture`).
#[test]
fn what_one_message_can_carry() {
    let chat = fixture();
    let mut config =
        openremote_bots::BotConfig::new("ops-bot", "Ops Bot", "ops", "claude").unwrap();
    config.memory_mode = openremote_bots::MemoryMode::Openremote;
    let connectors = [
        openremote_bots::ConnectorKind::Google,
        openremote_bots::ConnectorKind::Slack,
        openremote_bots::ConnectorKind::Github,
        openremote_bots::ConnectorKind::Webhook,
    ];
    let long = "remember this line\n".repeat(2_000);
    config.delegation_bot_ids = vec!["scout-bot".into()];
    let brief = |mode| {
        let listed = crate::bots::mcp::tools_of_a_chat(&config, mode);
        let tools: Vec<&str> = listed.iter().filter_map(|t| t["name"].as_str()).collect();
        let input = openremote_bots::BotBriefInput {
            config: &config,
            soul_md: &long,
            memory_md: Some(&long),
            active_connectors: &connectors,
            mode,
            external_trigger: None,
        };
        openremote_bots::build_bot_brief_with_tools(&input, &tools).text
    };
    let longest = [
        openremote_bots::BriefMode::Interactive,
        openremote_bots::BriefMode::LookAround,
    ]
    .map(brief)
    .into_iter()
    .max_by_key(String::len);
    *chat.desk.brief.lock().unwrap() = longest;
    // Five lines, each with an address of 80 characters and a title of 60.
    *chat.desk.tabs.lock().unwrap() = Some("t".repeat(1_000));
    chat.say(MessageRole::User, &long);
    for _ in 0..200 {
        chat.say(MessageRole::Assistant, &"an answer ".repeat(60));
    }
    chat.leave_conversation();
    let most = |argv: bool| {
        let context = Part::once(
            Kind::PluginContext("p@local".into()),
            "c".repeat(context_room(argv)),
        );
        let takes = Takes { tools: true, argv };
        chat.ledger
            .compose(&chat.id, "", Some(&worker()), takes, vec![context])
            .text
            .len()
    };
    let (usual, argv) = (most(false), most(true));
    println!("MEASURE one_message={usual} one_message_argv={argv}");
    assert!(usual <= 67_000, "{usual}");
    // Windows gives a command line 32,767 characters, and the user's own
    // words and the App's flags have to fit beside this.
    assert!(argv <= 26_000, "{argv}");

    // Told once, the next message carries none of it.
    let message = chat.compose("hi");
    chat.ledger.delivered(&chat.id, message);
    let mut store = chat.store.lock().unwrap();
    store.set_carry_transcript(&chat.id, None, false).unwrap();
    drop(store);
    assert_eq!(chat.send("hi"), "hi");
}

#[test]
fn server_hint_is_opt_in_and_once() {
    let chat = fixture();
    assert!(!chat.send("one").contains("<servers>"));
    *chat.desk.servers.lock().unwrap() = true;
    assert_eq!(chat.send("/help"), "/help");
    let takes = Takes {
        tools: false,
        argv: false,
    };
    let bare = chat.ledger.compose(&chat.id, "x", None, takes, vec![]);
    assert!(!bare.text.contains("<servers>"), "its App has no tools");
    drop(bare);
    assert_eq!(chat.send("two"), format!("two\n\n{SERVER_SETUP}"));
    assert_eq!(chat.send("three"), "three");
    // The App may have dropped it, and a fresh conversation never had it.
    chat.ledger.compacted(&chat.id);
    assert!(chat.send("four").contains(SERVER_SETUP));
    chat.send("/clear");
    assert!(chat.send("five").contains(SERVER_SETUP));
}

#[test]
fn failed_send_does_not_spend_hint() {
    let chat = fixture();
    *chat.desk.servers.lock().unwrap() = true;
    let lost = chat.compose("one");
    assert!(lost.text.contains(SERVER_SETUP));
    drop(lost);
    assert!(chat.send("two").contains(SERVER_SETUP));
    assert!(!chat.send("three").contains(SERVER_SETUP));
}

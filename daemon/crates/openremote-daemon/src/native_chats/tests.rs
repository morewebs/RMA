use super::*;
use std::fs;
use std::io::Write;

#[tokio::test]
async fn watcher_discovers_an_append_and_restart_keeps_consent() {
    let data = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let full = home.path().join("projects").join("fixture");
    fs::create_dir_all(&full).unwrap();
    let source = Source::new(AppKind::Claude, home.path().to_path_buf(), None);
    let id = source.id.clone();
    let mirror = NativeChats::open(data.path(), vec![source.clone()]);
    mirror.start();
    let mut rev = mirror.subscribe();
    assert!(!mirror.snapshot(&CatalogQuery::default()).unwrap().sources[0].enabled);
    mirror.configure(std::slice::from_ref(&id), true).unwrap();
    wait_for_revision(&mut rev, || {
        mirror.snapshot(&CatalogQuery::default()).unwrap().sources[0].status == "ready"
    })
    .await;
    let chat_id = "01800000-0000-7000-8000-000000000001";
    let path = full.join(format!("{chat_id}.jsonl"));
    let mut file = fs::File::create(&path).unwrap();
    writeln!(
        file,
        "{}",
        serde_json::json!({
            "type":"user","sessionId":chat_id,"message":{"role":"user","content":"Fixture prompt"}
        })
    )
    .unwrap();
    let catalog = || mirror.snapshot(&CatalogQuery::default()).unwrap();
    wait_for_revision(&mut rev, || catalog().rows.len() == 1).await;
    let row = catalog().rows.pop().unwrap();
    let first = mirror
        .history(
            &row.entry.id,
            NativeHistoryQuery {
                before: None,
                after: None,
                from: None,
            },
        )
        .unwrap();
    assert_eq!(first.items[0].text, "Fixture prompt");
    let revision = catalog().revision;
    writeln!(file, "{}", serde_json::json!({
        "type":"assistant","sessionId":chat_id,"message":{"role":"assistant","content":[{"type":"text","text":"Fixture reply"}]}
    })).unwrap();
    wait_for_revision(&mut rev, || catalog().revision > revision).await;
    let later = mirror
        .history(
            &row.entry.id,
            NativeHistoryQuery {
                before: None,
                after: Some(first.next),
                from: None,
            },
        )
        .unwrap();
    assert_eq!(later.items.len(), 1);
    assert_eq!(later.items[0].text, "Fixture reply");
    let restarted = NativeChats::open(data.path(), vec![source]);
    restarted.refresh(None);
    assert_eq!(
        restarted.snapshot(&CatalogQuery::default()).unwrap().rows[0]
            .entry
            .id,
        row.entry.id
    );
    mirror.configure(&[id], false).unwrap();
    assert!(matches!(
        mirror.history(
            &row.entry.id,
            NativeHistoryQuery {
                before: None,
                after: None,
                from: None,
            }
        ),
        Err(ReadError::NotFound)
    ));
}

async fn wait_for_revision(rev: &mut tokio::sync::watch::Receiver<u64>, ready: impl Fn() -> bool) {
    tokio::time::timeout(std::time::Duration::from_secs(4), async {
        while !ready() {
            rev.changed().await.unwrap();
        }
    })
    .await
    .expect("did not receive a live source update");
}

#[test]
fn same_length_replacement_rejects_the_old_history_cursor() {
    let data = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let project = home.path().join("projects").join("scratch");
    fs::create_dir_all(&project).unwrap();
    let source = Source::new(AppKind::Claude, home.path().to_path_buf(), None);
    let path = project.join("01800000-0000-7000-8000-000000000001.jsonl");
    let record = |content: &str| {
        format!(
            "{}\n",
            serde_json::json!({
                "type":"user", "sessionId":"01800000-0000-7000-8000-000000000001",
                "message":{"role":"user", "content":content},
            })
        )
    };
    fs::write(&path, record("Old snapshot")).unwrap();
    let mirror = NativeChats::open(data.path(), vec![source.clone()]);
    mirror.configure(&[source.id], true).unwrap();
    mirror.refresh(None);
    let id = mirror.snapshot(&CatalogQuery::default()).unwrap().rows[0]
        .entry
        .id
        .clone();
    let history = mirror
        .history(
            &id,
            NativeHistoryQuery {
                before: None,
                after: None,
                from: None,
            },
        )
        .unwrap();
    let stamp = fs::metadata(&path).unwrap().modified().unwrap();
    let replacement = project.join("replacement");
    fs::write(&replacement, record("New snapshot")).unwrap();
    fs::File::options()
        .write(true)
        .open(&replacement)
        .unwrap()
        .set_modified(stamp)
        .unwrap();
    fs::rename(replacement, &path).unwrap();
    assert!(matches!(
        mirror.history(
            &id,
            NativeHistoryQuery {
                before: None,
                after: Some(history.next),
                from: None,
            }
        ),
        Err(ReadError::Changed)
    ));
    mirror.refresh(None);
    let snapshot = mirror
        .history(
            &id,
            NativeHistoryQuery {
                before: None,
                after: None,
                from: None,
            },
        )
        .unwrap();
    assert_eq!(snapshot.items[0].text, "New snapshot");
}

#[test]
fn a_missing_project_subtree_is_not_an_empty_successful_scan() {
    let data = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let projects = home.path().join("projects");
    let project = projects.join("scratch");
    fs::create_dir_all(&project).unwrap();
    let source = Source::new(AppKind::Claude, home.path().to_path_buf(), None);
    let chat = "01800000-0000-7000-8000-000000000001";
    fs::write(project.join(format!("{chat}.jsonl")), format!("{}\n", serde_json::json!({
        "type":"user", "sessionId":chat, "message":{"role":"user","content":"Do not disappear"}
    }))).unwrap();
    let mirror = NativeChats::open(data.path(), vec![source.clone()]);
    mirror.configure(&[source.id], true).unwrap();
    mirror.refresh(None);
    assert_eq!(
        mirror
            .snapshot(&CatalogQuery::default())
            .unwrap()
            .rows
            .len(),
        1
    );
    let offline = home.path().join("mount-in-transition");
    fs::rename(&projects, &offline).unwrap();
    mirror.refresh(None);
    let stale = mirror.snapshot(&CatalogQuery::default()).unwrap();
    assert_eq!(stale.rows.len(), 1);
    assert_eq!(stale.sources[0].status, "unavailable");
    fs::rename(offline, projects).unwrap();
    mirror.refresh(None);
    assert_eq!(
        mirror.snapshot(&CatalogQuery::default()).unwrap().sources[0].status,
        "ready"
    );
}

#[test]
fn edited_middle_of_history_cannot_be_mistaken_for_an_append() {
    let data = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let proj = home.path().join("projects").join("fixture");
    fs::create_dir_all(&proj).unwrap();
    let source = Source::new(AppKind::Claude, home.path().to_path_buf(), None);
    let chat = "01800000-0000-7000-8000-000000000001";
    let path = proj.join(format!("{chat}.jsonl"));
    let line = |text: &str| {
        format!(
            "{}\n",
            serde_json::json!({
                "type":"user", "sessionId":chat, "message":{"role":"user","content":text}
            })
        )
    };
    let head = line("First record");
    let tail = line(&"Existing messages. ".repeat(32));
    fs::write(&path, format!("{head}{}{tail}", line("Old middle"))).unwrap();
    let mirror = NativeChats::open(data.path(), vec![source.clone()]);
    mirror.configure(&[source.id], true).unwrap();
    mirror.refresh(None);
    let id = mirror.snapshot(&CatalogQuery::default()).unwrap().rows[0]
        .entry
        .id
        .clone();
    let first = mirror
        .history(
            &id,
            NativeHistoryQuery {
                before: None,
                after: None,
                from: None,
            },
        )
        .unwrap();
    fs::write(
        &path,
        format!(
            "{head}{}{tail}{}",
            line("New middle"),
            line("Another message")
        ),
    )
    .unwrap();
    mirror.refresh(None);
    assert!(matches!(
        mirror.history(
            &id,
            NativeHistoryQuery {
                before: None,
                after: Some(first.next),
                from: None,
            }
        ),
        Err(ReadError::Changed)
    ));
}

#[cfg(windows)]
#[test]
fn windows_network_paths_are_not_approved_sources() {
    use std::path::Path;
    for path in [
        r"\\server\share\history",
        r"\\?\UNC\server\share",
        r"\\.\pipe\history",
    ] {
        assert!(!provider::local_path(Path::new(path)));
    }
}

/// One log as Claude Code writes it for a chat RMA started, with this message.
fn log_of_rma(home: &Path, chat: &str, message: &str) {
    let project = home.join("projects").join("fixture");
    fs::create_dir_all(&project).unwrap();
    let record = serde_json::json!({
        "type":"user", "sessionId":chat, "cwd":"C:/fixture", "entrypoint":"openremote-rs",
        "message":{"role":"user","content":[{"type":"text","text":message}]}
    });
    fs::write(project.join(format!("{chat}.jsonl")), format!("{record}\n")).unwrap();
}

#[test]
fn a_chat_is_named_by_the_persons_words_and_never_by_what_rma_added() {
    let data = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let brief = "<rma-bot-brief>\n# Bot Brief: Scout (@scout)\n\nBe kind.\n</rma-bot-brief>";
    let tabs = "<openremote-browser>\nThese tabs are open\n</openremote-browser>";
    let said = "01800000-0000-7000-8000-000000000001";
    let silent = "01800000-0000-7000-8000-000000000002";
    log_of_rma(
        home.path(),
        said,
        &format!("{brief}\n\nFind a map\n\n{tabs}"),
    );
    log_of_rma(home.path(), silent, brief);
    let source = Source::new(AppKind::Claude, home.path().to_path_buf(), None);
    let mirror = NativeChats::open(data.path(), vec![source.clone()]);
    mirror.configure(&[source.id], true).unwrap();
    mirror.refresh(None);
    let rows = mirror.snapshot(&CatalogQuery::default()).unwrap().rows;
    let of = |chat: &str| rows.iter().find(|row| row.entry.native_id == chat).unwrap();
    assert_eq!(of(said).entry.title, "Find a map");
    assert_eq!(
        of(silent).entry.title,
        "Scout",
        "nobody spoke: the bot's name"
    );
    let read = |chat: &str| {
        let query = NativeHistoryQuery {
            before: None,
            after: None,
            from: None,
        };
        mirror.history(&of(chat).entry.id, query).unwrap().items
    };
    assert_eq!(read(said)[0].text, "Find a map");
    assert!(read(silent).is_empty());
    let found = |q: &str| {
        let query = CatalogQuery {
            q: Some(q.into()),
            ..CatalogQuery::default()
        };
        mirror.snapshot(&query).unwrap().rows.len()
    };
    assert_eq!((found("find a map"), found("rma-bot-brief")), (1, 0));
}

const ASKED: NativeHistoryQuery = NativeHistoryQuery {
    before: None,
    after: None,
    from: None,
};

fn no_pictures(_: &str, _: &'static str, _: &[u8]) -> std::io::Result<()> {
    Ok(())
}

/// A stopped RMA chat that goes on with this conversation.
fn chat_on(
    id: openremote_core::SessionId,
    read: &continued::Continued,
) -> openremote_core::Session {
    serde_json::from_value(serde_json::json!({
        "id": id, "harness": read.app, "status": "stopped", "created_at": 1, "updated_at": 1,
        "harness_session_ref": read.native_id, "next_turn": read.next_turn,
        "workspace": read.workspace,
    }))
    .unwrap()
}

#[test]
fn a_compressed_codex_log_lists_and_reads_like_a_plain_one() {
    use ruzstd::encoding::{CompressionLevel, compress_to_vec};
    let data = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let day = home.path().join("sessions/2026/12/09");
    fs::create_dir_all(&day).unwrap();
    let id = "01800000-0000-7000-8000-000000000007";
    let log = format!(
        "{}\n{}\n",
        serde_json::json!({"type":"session_meta","payload":{"id":id,"source":"cli","cwd":"C:/x"}}),
        serde_json::json!({"type":"response_item","payload":{"type":"message","role":"user",
            "content":[{"type":"input_text","text":"Packed words"}]}}),
    );
    let name = format!("rollout-2026-12-09T14-00-00-{id}.jsonl.zst");
    let packed = compress_to_vec(log.as_bytes(), CompressionLevel::Uncompressed);
    fs::write(day.join(name), packed).unwrap();
    let source = Source::new(AppKind::Codex, home.path().to_path_buf(), None);
    let mirror = NativeChats::open(data.path(), vec![source.clone()]);
    mirror.configure(&[source.id], true).unwrap();
    mirror.refresh(None);
    let rows = mirror.snapshot(&CatalogQuery::default()).unwrap().rows;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].entry.title, "Packed words");
    assert!(!rows[0].entry.running);
    let page = mirror.history(&rows[0].entry.id, ASKED).unwrap();
    assert_eq!(page.events[0]["message"]["text"], "Packed words");
}

#[test]
fn a_page_reads_past_bookkeeping_to_what_was_said() {
    let data = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let project = home.path().join("projects").join("fixture");
    fs::create_dir_all(&project).unwrap();
    let id = "01800000-0000-7000-8000-000000000001";
    let mut log = format!(
        "{}\n",
        serde_json::json!({"type":"user","sessionId":id,"message":{"role":"user","content":"First words"}})
    );
    for _ in 0..300 {
        log.push_str("{\"type\":\"attachment\",\"attachment\":{\"type\":\"hook_success\"}}\n");
    }
    fs::write(project.join(format!("{id}.jsonl")), log).unwrap();
    let source = Source::new(AppKind::Claude, home.path().to_path_buf(), None);
    let mirror = NativeChats::open(data.path(), vec![source.clone()]);
    mirror.configure(&[source.id], true).unwrap();
    mirror.refresh(None);
    let row = mirror
        .snapshot(&CatalogQuery::default())
        .unwrap()
        .rows
        .pop()
        .unwrap();
    let page = mirror.history(&row.entry.id, ASKED).unwrap();
    assert_eq!(page.events.len(), 1);
    assert_eq!(page.events[0]["message"]["text"], "First words");
    assert!(page.before.is_none());
}

#[test]
fn turns_added_in_the_original_app_come_in_once_and_rmas_own_never() {
    let data = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let day = home.path().join("sessions/2026/12/09");
    fs::create_dir_all(&day).unwrap();
    let id = "01800000-0000-7000-8000-000000000008";
    let path = day.join(format!("rollout-2026-12-09T14-00-00-{id}.jsonl"));
    let turn = |text: &str| {
        [
            serde_json::json!({"type":"event_msg","payload":{"type":"task_started"}}),
            serde_json::json!({"type":"response_item","payload":{"type":"message","role":"user",
                "content":[{"type":"input_text","text":text}]}}),
            serde_json::json!({"type":"event_msg","payload":{"type":"task_complete"}}),
        ]
        .map(|record| format!("{record}\n"))
        .concat()
    };
    let meta = serde_json::json!({"type":"session_meta","payload":{
        "id":id,"source":"cli","cwd":folder.path()}});
    fs::write(&path, format!("{meta}\n{}", turn("Start"))).unwrap();
    let source = Source::new(AppKind::Codex, home.path().to_path_buf(), None);
    let mirror = NativeChats::open(data.path(), vec![source.clone()]);
    mirror
        .configure(std::slice::from_ref(&source.id), true)
        .unwrap();
    mirror.refresh(None);
    let row = mirror
        .snapshot(&CatalogQuery::default())
        .unwrap()
        .rows
        .pop()
        .unwrap();
    let read = mirror
        .read_whole(&row.entry.id, false, no_pictures)
        .unwrap();
    assert_eq!(read.next_turn, 1);
    let chat = openremote_core::SessionId::new();
    mirror.link(chat, &read).unwrap();
    let session = chat_on(chat, &read);

    let mut log = fs::File::options().append(true).open(&path).unwrap();
    // The person says the same words here and there: only RMA's go.
    for text in ["go on", "from the terminal", "go on"] {
        log.write_all(turn(text).as_bytes()).unwrap();
    }
    // Another start of the daemon still knows where it was.
    let mirror = NativeChats::open(data.path(), vec![source]);
    let added = mirror
        .catch_up(&session, None, &["go on".into()], no_pictures)
        .unwrap()
        .unwrap();
    let said: Vec<_> = added
        .events
        .iter()
        .filter_map(|(_, event)| match event {
            openremote_core::EventPayload::MessageAdded { message } => {
                Some((message.turn, message.text.as_str()))
            }
            _ => None,
        })
        .collect();
    assert_eq!(said, [(1, "from the terminal"), (2, "go on")]);
    mirror.caught_up(&chat, &added, 9);
    assert_eq!(mirror.seen(&chat), Some(9));
    let again = mirror.catch_up(&session, None, &[], no_pictures).unwrap();
    assert!(again.unwrap().events.is_empty());
}

/// An RMA chat that goes on with a Codex log of one turn.
struct Linked {
    _data: tempfile::TempDir,
    home: tempfile::TempDir,
    _folder: tempfile::TempDir,
    mirror: Arc<NativeChats>,
    path: PathBuf,
    session: openremote_core::Session,
}

const THREAD: &str = "01800000-0000-7000-8000-000000000009";

/// A Codex turn as a log that names its turns has it.
fn named_turn(id: &str, text: &str) -> String {
    [
        serde_json::json!({"type":"event_msg","payload":{"type":"task_started","turn_id":id}}),
        serde_json::json!({"type":"turn_context","payload":{"turn_id":id}}),
        serde_json::json!({"type":"response_item","payload":{"type":"message","role":"user",
            "content":[{"type":"input_text","text":text}]}}),
        serde_json::json!({"type":"event_msg","payload":{"type":"task_complete","turn_id":id}}),
    ]
    .map(|record| format!("{record}\n"))
    .concat()
}

impl Linked {
    fn new() -> Self {
        let data = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();
        let folder = tempfile::tempdir().unwrap();
        let day = home.path().join("sessions/2026/12/09");
        fs::create_dir_all(&day).unwrap();
        let path = day.join(format!("rollout-2026-12-09T14-00-00-{THREAD}.jsonl"));
        let meta = serde_json::json!({"type":"session_meta","payload":{
            "id":THREAD,"source":"cli","cwd":folder.path()}});
        fs::write(&path, format!("{meta}\n{}", named_turn("t0", "Start"))).unwrap();
        let source = Source::new(AppKind::Codex, home.path().to_path_buf(), None);
        let mirror = NativeChats::open(data.path(), vec![source.clone()]);
        mirror.configure(&[source.id], true).unwrap();
        mirror.refresh(None);
        let row = mirror
            .snapshot(&CatalogQuery::default())
            .unwrap()
            .rows
            .pop();
        let read = mirror
            .read_whole(&row.unwrap().entry.id, false, no_pictures)
            .unwrap();
        let chat = openremote_core::SessionId::new();
        mirror.link(chat, &read).unwrap();
        let session = chat_on(chat, &read);
        Self {
            _data: data,
            home,
            _folder: folder,
            mirror,
            path,
            session,
        }
    }

    fn write(&self, records: &str) {
        let mut log = fs::File::options().append(true).open(&self.path).unwrap();
        log.write_all(records.as_bytes()).unwrap();
    }

    fn catch_up(&self, said: &[String]) -> Result<Option<continued::CaughtUp>, String> {
        self.mirror
            .catch_up(&self.session, Some(self.home.path()), said, no_pictures)
    }

    /// What catching up adds, and that it is not added again.
    fn added(&self, said: &[String]) -> Vec<String> {
        let read = self.catch_up(said).unwrap().unwrap();
        self.mirror.caught_up(&self.session.id, &read, 1);
        let words = |(_, event): &Dated| match event {
            openremote_core::EventPayload::MessageAdded { message } => Some(message.text.clone()),
            openremote_core::EventPayload::NoteAdded { text } => Some(text.clone()),
            _ => None,
        };
        assert!(self.catch_up(&[]).unwrap().unwrap().events.is_empty());
        read.events.iter().filter_map(words).collect()
    }
}

#[test]
fn rmas_own_codex_turns_are_known_by_their_names() {
    let chat = Linked::new();
    chat.mirror.own_turn(&chat.session.id, "own-1".into());
    chat.mirror.own_turn(&chat.session.id, "own-2".into());
    // A compaction RMA asked for has no words, and a message with a picture
    // or a review reads otherwise in the log than it was sent.
    chat.write(
        &[
            r#"{"type":"event_msg","payload":{"type":"task_started","turn_id":"own-1"}}"#,
            r#"{"type":"compacted","payload":{"message":"Short"}}"#,
            r#"{"type":"event_msg","payload":{"type":"task_complete","turn_id":"own-1"}}"#,
            "",
        ]
        .join("\n"),
    );
    chat.write(&named_turn("own-2", "Not as it was sent"));
    let sent = ["/compact".to_string(), "Look at this".to_string()];
    assert!(chat.added(&sent).is_empty());
    // The same words from another program are its own turn.
    chat.write(&named_turn("theirs", "Look at this"));
    assert_eq!(chat.added(&sent), ["Look at this"]);
    // Notes alone are no turn that was missed.
    chat.write(&format!(
        "{}\n",
        r#"{"type":"compacted","payload":{"message":"Short"}}"#
    ));
    assert!(chat.added(&[]).is_empty());
}

#[test]
fn a_log_is_found_where_its_app_put_it_or_the_send_is_refused() {
    use ruzstd::encoding::{CompressionLevel, compress_to_vec};
    let mut chat = Linked::new();
    chat.write(&named_turn("a", "Before it moved"));
    let moved = chat.home.path().join("sessions/2026/12/10");
    fs::create_dir_all(&moved).unwrap();
    let moved = moved.join(format!("rollout-2026-12-10T09-00-00-{THREAD}.jsonl"));
    fs::rename(&chat.path, &moved).unwrap();
    chat.path = moved.clone();
    assert_eq!(chat.added(&[]), ["Before it moved"]);

    chat.write(&named_turn("b", "Before it was packed"));
    let bytes = fs::read(&moved).unwrap();
    let packed = moved.with_extension("jsonl.zst");
    fs::write(
        &packed,
        compress_to_vec(&bytes[..], CompressionLevel::Fastest),
    )
    .unwrap();
    fs::remove_file(&moved).unwrap();
    assert_eq!(chat.added(&[]), ["Before it was packed"]);

    fs::write(&packed, "not a log").unwrap();
    let refused = chat.catch_up(&[]).err().unwrap();
    assert!(refused.contains("could not read this chat's history in Codex"));
    fs::remove_file(&packed).unwrap();
    assert!(chat.catch_up(&[]).is_err());

    // One that was written anew is readable: the chat goes on and says so.
    fs::write(
        &moved,
        &bytes[..bytes.iter().position(|b| *b == b'\n').unwrap() + 1],
    )
    .unwrap();
    let added = chat.added(&[]);
    assert_eq!(added.len(), 1);
    assert!(added[0].contains("earlier history"));
}

#[test]
fn a_chat_another_program_writes_in_is_held_and_rmas_own_turn_is_not() {
    let chat = Linked::new();
    let held = || {
        chat.mirror
            .held_elsewhere(&chat.session, Some(chat.home.path().to_path_buf()))
    };
    assert_eq!(held(), (Open::No, None));
    let begun = r#"{"type":"event_msg","payload":{"type":"task_started","turn_id":"open"}}"#;
    chat.write(&format!("{begun}\n"));
    assert_eq!(held(), (Open::Elsewhere, None), "a turn is being written");
    // The same turn, when it is RMA's and was cut off.
    chat.mirror.own_turn(&chat.session.id, "open".into());
    assert_eq!(held(), (Open::No, None));
}

#[test]
fn a_chat_is_told_once_that_it_is_in_doubt() {
    let data = tempfile::tempdir().unwrap();
    let mirror = NativeChats::open(data.path(), Vec::new());
    let chat = openremote_core::SessionId::new();
    assert!(mirror.first_doubt(chat));
    assert!(!mirror.first_doubt(chat));
}

/// The messages Search finds: the chat, the message's id and what it reads.
fn found(
    search: &crate::chat_search::ChatSearch,
    mirror: &Arc<NativeChats>,
    typed: &str,
) -> (Vec<(String, String, String)>, crate::chat_search::Unread) {
    use crate::chat_search::{Place, Query, Source as From};
    let store = tempfile::tempdir().unwrap();
    let store = openremote_core::Store::open(store.path().to_path_buf()).unwrap();
    let store = Arc::new(std::sync::Mutex::new(store));
    let ledger = crate::ledger::Ledger::new(Arc::clone(&store));
    let logs = mirror.listed(&store, &ledger);
    let places: Vec<_> = logs
        .iter()
        .map(|log| Place {
            id: log.id().to_owned(),
            log: From::Outside(Box::new(log.clone())),
            head: log.size(),
            rewinds: log.began(),
        })
        .collect();
    let soon = std::time::Instant::now() + Duration::from_secs(20);
    let unread = search.read(&places, soon);
    let hits = search
        .find(&places, &Query::new(typed).unwrap(), 10, 3)
        .hits
        .into_iter()
        .map(|hit| {
            let title = logs[hit.place].title().to_owned();
            (title, hit.message, hit.excerpt.concat())
        })
        .collect();
    (hits, unread)
}

#[test]
fn search_reads_plain_and_compressed_logs_as_their_view_does_and_writes_nothing() {
    use ruzstd::encoding::{CompressionLevel, compress_to_vec};
    use serde_json::json;
    let data = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let project = home.path().join("projects").join("fixture");
    fs::create_dir_all(&project).unwrap();
    let id = "01800000-0000-7000-8000-000000000001";
    let claude = |kind: &str, content: serde_json::Value| {
        format!(
            "{}\n",
            json!({"type":kind,"sessionId":id,"timestamp":"2026-12-09T14:00:00Z","message":{"role":kind,"content":content}})
        )
    };
    let path = project.join(format!("{id}.jsonl"));
    let first = claude("user", json!("Where is the lighthouse?"));
    let log = [
        first.clone(),
        claude("user", json!("<system-reminder>lighthouse</system-reminder>")),
        claude("assistant", json!([{"type":"tool_use","id":"t","name":"Read","input":{"path":"lighthouse"}}])),
        claude("user", json!([{"type":"tool_result","tool_use_id":"t","content":"a \"text\" of the lighthouse"}])),
        claude("assistant", json!([{"type":"thinking","thinking":"lighthouse"},{"type":"text","text":"این كتاب"}])),
    ]
    .concat();
    fs::write(&path, &log).unwrap();
    let day = home.path().join("sessions/2026/12/09");
    fs::create_dir_all(&day).unwrap();
    let packed_id = "01800000-0000-7000-8000-000000000007";
    let said = |role: &str, text: &str| {
        format!(
            "{}\n",
            json!({"type":"response_item","payload":{"type":"message","role":role,"content":[{"type":"input_text","text":text}]}})
        )
    };
    let meta =
        json!({"type":"session_meta","payload":{"id":packed_id,"source":"cli","cwd":"C:/x"}});
    let ahead = format!("{meta}\n{}", said("developer", "lighthouse rules"));
    let parts = [ahead.clone(), said("user", "A packed lighthouse")];
    // Codex may write more than one frame.
    let packed: Vec<u8> = parts
        .iter()
        .flat_map(|part| compress_to_vec(part.as_bytes(), CompressionLevel::Fastest))
        .collect();
    fs::write(
        day.join(format!("rollout-2026-12-09T14-00-00-{packed_id}.jsonl.zst")),
        packed,
    )
    .unwrap();
    let sources = [AppKind::Claude, AppKind::Codex]
        .map(|app| Source::new(app, home.path().to_path_buf(), None));
    let ids = sources.clone().map(|source| source.id);
    let mirror = NativeChats::open(data.path(), sources.to_vec());
    let search = crate::chat_search::ChatSearch::outside();
    mirror.refresh(None);
    assert!(found(&search, &mirror, "lighthouse").0.is_empty(), "off");
    mirror.configure(&ids, true).unwrap();
    assert!(!mirror.all_listed());
    mirror.refresh(None);
    assert!(mirror.all_listed());
    let (mut hits, unread) = found(&search, &mirror, "lighthouse");
    hits.sort();
    let hit = |title: &str, at: usize, text: &str| {
        (
            title.to_string(),
            format!("native-{at}-0"),
            text.to_string(),
        )
    };
    assert_eq!(
        hits,
        [
            hit("A packed lighthouse", ahead.len(), "A packed lighthouse"),
            hit("Where is the lighthouse?", 0, "Where is the lighthouse?"),
        ]
    );
    assert_eq!(unread, crate::chat_search::Unread::default());
    assert_eq!(found(&search, &mirror, "کتاب").0.len(), 1);
    assert_eq!(fs::read_to_string(&path).unwrap(), log);

    // The id leads to the message: everything from it on, and what is ahead.
    let of = |app: &str| {
        let rows = mirror.snapshot(&CatalogQuery::default()).unwrap().rows;
        let row = rows.into_iter().find(|row| row.entry.app.key() == app);
        row.unwrap().entry.id
    };
    let from = |chat: &str, from: usize| {
        let query = NativeHistoryQuery {
            before: None,
            after: None,
            from: Some(from as u64),
        };
        mirror.history(chat, query)
    };
    let page = from(&of("codex"), ahead.len()).unwrap();
    assert_eq!(page.events.len(), 1);
    assert_eq!(page.events[0]["message"]["id"], hits[0].1.as_str());
    let page = from(&of("claude"), first.len()).unwrap();
    assert_eq!(page.events[0]["message"]["id"], "native-0-0");
    assert_eq!(page.events.last().unwrap()["message"]["text"], "این كتاب");
    assert!(matches!(from(&of("claude"), 3), Err(ReadError::Changed)));

    // It goes on, and only what is new is read.
    let mut file = fs::File::options().append(true).open(&path).unwrap();
    let more = claude("user", json!("Thanks for the lighthouse"));
    file.write_all(more.as_bytes()).unwrap();
    mirror.refresh(None);
    let (hits, _) = found(&search, &mirror, "thanks");
    assert_eq!(hits[0].1, format!("native-{}-0", log.len()));
    assert_eq!(found(&search, &mirror, "lighthouse").0.len(), 3);

    // Two different copies: neither is searched, and that is said.
    let other = home.path().join("projects").join("other");
    fs::create_dir_all(&other).unwrap();
    let changed = log.replace("Where", "There");
    fs::write(other.join(format!("{id}.jsonl")), changed).unwrap();
    mirror.refresh(None);
    let (hits, unread) = found(&search, &mirror, "lighthouse");
    assert_eq!((hits.len(), unread.left_out), (1, 1));

    mirror.configure(&ids, false).unwrap();
    assert!(found(&search, &mirror, "lighthouse").0.is_empty());
}

/// A Claude Code log: a question, then these records, then its bookkeeping.
fn titled_log(home: &Path, chat: &str, records: &[serde_json::Value], after: usize) {
    let project = home.join("projects").join("fixture");
    fs::create_dir_all(&project).unwrap();
    let mut log = serde_json::json!({
        "type":"user", "sessionId":chat, "cwd":"C:/fixture",
        "message":{"role":"user","content":"install the thing"}
    })
    .to_string();
    for record in records {
        log.push_str(&format!("\n{record}"));
    }
    for n in 0..after {
        let note = serde_json::json!({"type":"mode","sessionId":chat,"n":n});
        log.push_str(&format!("\n{note}"));
    }
    fs::write(project.join(format!("{chat}.jsonl")), log + "\n").unwrap();
}

#[test]
fn a_chat_has_the_title_claude_code_wrote_unless_one_was_typed_there() {
    let data = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let chat = |n: u8| format!("01800000-0000-7000-8000-00000000000{n}");
    let ai = |of: &str, title: &str| serde_json::json!({"type":"ai-title","aiTitle":title,"sessionId":of});
    let typed = |of: &str, title: &str| serde_json::json!({"type":"custom-title","customTitle":title,"sessionId":of});
    let (plain, written, named, foreign) = (chat(1), chat(2), chat(3), chat(4));
    titled_log(home.path(), &plain, &[], 3);
    let twice = [
        ai(&written, "Old title"),
        ai(&written, "Install the thing plugin"),
    ];
    titled_log(home.path(), &written, &twice, 24);
    let both = [typed(&named, "My name"), ai(&named, "Its name")];
    titled_log(home.path(), &named, &both, 2);
    titled_log(home.path(), &foreign, &[ai(&plain, "Not this chat")], 2);
    let source = Source::new(AppKind::Claude, home.path().to_path_buf(), None);
    let mirror = NativeChats::open(data.path(), vec![source.clone()]);
    mirror.configure(&[source.id], true).unwrap();
    mirror.refresh(None);
    let rows = mirror.snapshot(&CatalogQuery::default()).unwrap().rows;
    let title = |chat: &str| {
        let row = rows.iter().find(|row| row.entry.native_id == chat).unwrap();
        row.entry.title.clone()
    };
    assert_eq!(title(&plain), "install the thing");
    assert_eq!(title(&written), "Install the thing plugin");
    assert_eq!(title(&named), "My name");
    assert_eq!(title(&foreign), "install the thing");
    let own = mirror.app_titles();
    assert_eq!(own.len(), 2);
    assert_eq!(own[&("claude".to_string(), named)], "My name");
}

#[test]
fn a_codex_chat_has_the_last_name_in_the_index_and_its_own_words_without_one() {
    let data = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let day = home
        .path()
        .join("sessions")
        .join("2026")
        .join("01")
        .join("01");
    fs::create_dir_all(&day).unwrap();
    let chat = "01800000-0000-7000-8000-000000000001";
    let records = [
        serde_json::json!({"type":"session_meta","payload":{"id":chat,"cwd":"C:/fixture"}}),
        serde_json::json!({"type":"response_item","payload":{
            "type":"message","role":"user","content":[{"type":"input_text","text":"build a page"}]
        }}),
    ];
    let log = records.map(|record| record.to_string()).join("\n") + "\n";
    fs::write(
        day.join(format!("rollout-2026-01-01T00-00-00-{chat}.jsonl")),
        log,
    )
    .unwrap();
    let source = Source::new(AppKind::Codex, home.path().to_path_buf(), None);
    let root = source.root.clone();
    let mirror = NativeChats::open(data.path(), vec![source.clone()]);
    mirror.configure(&[source.id], true).unwrap();
    let title = || {
        let mut rows = mirror.snapshot(&CatalogQuery::default()).unwrap().rows;
        rows.pop().unwrap().entry.title
    };
    mirror.refresh(None);
    assert_eq!(title(), "build a page");
    assert!(mirror.app_titles().is_empty());
    let index = root.join("session_index.jsonl");
    let named = |name: &str| serde_json::json!({"id":chat,"thread_name":name}).to_string();
    let lines = [
        named("Build page"),
        "not a line".into(),
        named("Build landing page"),
    ];
    fs::write(&index, lines.join("\n")).unwrap();
    // The log is not read again for this: only the index changed.
    let changed = BTreeSet::from([index.clone()]);
    mirror.refresh(Some(&changed));
    assert_eq!(title(), "Build landing page");
    fs::remove_file(&index).unwrap();
    mirror.refresh(Some(&changed));
    assert_eq!(title(), "build a page");
}

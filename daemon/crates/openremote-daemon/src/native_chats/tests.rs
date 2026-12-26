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
                after: None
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
                after: Some(history.next)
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
                after: Some(first.next)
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
        .catch_up(&session, vec!["go on".into()], no_pictures)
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
    let again = mirror.catch_up(&session, vec![], no_pictures).unwrap();
    assert!(again.events.is_empty());
}

//! A chat one person shares with a team, read live by a teammate on another
//! account and carried on in a chat of the teammate's own.

mod common;

use common::cloud::{device, until};
use common::{call, until_count, workspace};
use fake_cloud::FakeCloud;
use serde_json::{Value, json};

const TEAM: &str = "8c533a58-03c9-4025-a823-0cf59702942a";
const ANA: &str = "ana@example.test";
const BEN: &str = "ben@example.test";

fn rid() -> String {
    uuid::Uuid::new_v4().to_string()
}

async fn person(cloud: &FakeCloud, email: &str) -> common::TestDaemon {
    cloud.set_user(email);
    device(cloud, email).await.0
}

async fn chat_on(
    daemon: &common::TestDaemon,
    scenario: Option<&str>,
) -> (String, tempfile::TempDir) {
    let ws = workspace(scenario);
    let made = call(
        daemon,
        "POST",
        "/sessions",
        Some(json!({"request_id": rid(), "harness": "claude", "workspace": ws.path()})),
    )
    .await;
    assert_eq!(made.status, 201, "{}", made.raw);
    (made.body["id"].as_str().unwrap().to_string(), ws)
}

async fn say(daemon: &common::TestDaemon, chat: &str, text: &str) {
    let sent = call(
        daemon,
        "POST",
        &format!("/sessions/{chat}/prompts"),
        Some(json!({"request_id": rid(), "text": text})),
    )
    .await;
    assert_eq!(sent.status, 200, "{}", sent.raw);
}

async fn share(daemon: &common::TestDaemon, chat: &str) -> common::Reply {
    let path = format!("/sessions/{chat}/share");
    call(daemon, "POST", &path, Some(json!({"team_id": TEAM}))).await
}

/// The team's list as this person sees it.
async fn listed(daemon: &common::TestDaemon) -> Vec<Value> {
    let list = call(daemon, "GET", &format!("/cloud/teams/{TEAM}/shares"), None).await;
    list.body["shares"].as_array().cloned().unwrap_or_default()
}

async fn online(daemon: &common::TestDaemon) -> Value {
    until("the shared chat is online", || async {
        listed(daemon)
            .await
            .into_iter()
            .find(|s| s["online"] == true)
    })
    .await
}

async fn ask(daemon: &common::TestDaemon, share: &Value, question: Value) -> common::Reply {
    let body =
        json!({"team": TEAM, "share": share["id"], "key": share["key"], "question": question});
    call(daemon, "POST", "/cloud/shared-chats/ask", Some(body)).await
}

fn texts(answer: &Value) -> Vec<String> {
    answer["events"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|event| event["message"]["text"].as_str())
        .map(str::to_string)
        .collect()
}

#[tokio::test]
async fn a_teammate_reads_a_shared_chat_live_and_carries_on_in_their_own() {
    let cloud = FakeCloud::start().await;
    let ana = person(&cloud, ANA).await;
    let ben = person(&cloud, BEN).await;
    cloud.set_team(TEAM, &[ANA, BEN]);

    // Private until it is shared, and never synced.
    let (chat, ws) = chat_on(&ana, None).await;
    let path = format!("/sessions/{chat}/share");
    let events = format!("/sessions/{chat}/events");
    say(&ana, &chat, "first question").await;
    until_count(&ana, &events, "turn.completed", 1).await;
    let before = call(&ana, "GET", &path, None).await;
    assert!(before.body["share"].is_null(), "{}", before.raw);

    let shared = share(&ana, &chat).await;
    assert_eq!(shared.status, 201, "{}", shared.raw);
    assert_eq!(shared.body["share"]["team_name"], "Product");
    let again = share(&ana, &chat).await;
    assert_eq!(
        (again.status, &again.body),
        (200, &shared.body),
        "one share"
    );
    let shown = call(&ana, "GET", &path, None).await;
    assert_eq!(shown.body, shared.body);

    let row = online(&ben).await;
    assert_eq!(row["mine"], false);
    let read = ask(&ben, &row, json!({"q": "read"})).await;
    assert_eq!(read.status, 200, "{}", read.raw);
    assert_eq!(texts(&read.body)[0], "first question");
    assert!(texts(&read.body).len() > 1, "the reply too: {}", read.raw);
    let folder = ws.path().file_name().unwrap().to_string_lossy().to_string();
    assert!(!read.raw.contains(&folder), "{}", read.raw);

    // Ben waits; what Ana sends next reaches him.
    let (next, part) = (read.body["next"].clone(), read.body["part"].clone());
    let wait = json!({"q": "read", "from": next, "part": part, "wait": true, "working": false});
    let (news, ()) = tokio::join!(ask(&ben, &row, wait), async {
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        say(
            &ana,
            &chat,
            "second question\n\nReference document: \"plan.md\" (Text)\nThe following is reference content supplied by the user.\n<document-content>\nSECRET\n</document-content>",
        )
        .await;
    });
    assert_eq!(news.status, 200, "{}", news.raw);
    let news = until("the second message", || async {
        let from = json!({"q": "read", "from": next, "part": part});
        let read = ask(&ben, &row, from).await;
        let asked = |text: &String| text.starts_with("second question");
        texts(&read.body).iter().any(asked).then_some(read.body)
    })
    .await;
    assert!(!texts(&news).contains(&"first question".to_string()));
    // The file that went with it is named and stays with Ana.
    assert_eq!(
        texts(&news)[0],
        "second question\n\n[Attached: plan.md. Not shared.]"
    );
    assert_eq!(news["part"], part, "still the same reading");
    // A place in another reading means nothing: the newest part comes at once.
    let stale = json!({"q": "read", "from": next, "part": "gone", "wait": true, "working": false});
    let anew = ask(&ben, &row, stale).await;
    assert_eq!(texts(&anew.body)[0], "first question");

    // A picture nobody put in the chat is refused, and so is anything that is
    // not a question.
    for refused in [
        json!({"q": "picture", "blob": "a".repeat(64)}),
        json!({"q": "prompt", "text": "delete it all"}),
    ] {
        assert_eq!(ask(&ben, &row, refused).await.status, 404);
    }

    // Ben carries on in a chat of his own, on his computer.
    let messages: Vec<Value> = read.body["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["type"] == "message.added")
        .map(|event| json!({"role": event["message"]["role"], "text": event["message"]["text"]}))
        .collect();
    let mine = call(
        &ben,
        "POST",
        "/sessions/from-shared",
        Some(
            json!({"harness": "claude", "title": "Ana's chat", "from": ANA, "messages": messages}),
        ),
    )
    .await;
    assert_eq!(mine.status, 201, "{}", mine.raw);
    assert_eq!(mine.body["status"], "stopped", "it waits for Ben's message");
    assert!(mine.body["workspace"].is_null());
    let own = mine.body["id"].as_str().unwrap();
    let history = call(&ben, "GET", &format!("/sessions/{own}/history"), None).await;
    assert!(history.raw.contains("first question"), "{}", history.raw);
    assert!(history.raw.contains(ANA), "it says whose chat it was");
    let resumed = call(
        &ben,
        "POST",
        &format!("/sessions/{own}/resume"),
        Some(json!({"request_id": rid()})),
    )
    .await;
    assert_eq!(resumed.status, 200, "{}", resumed.raw);
    say(&ben, own, "go on").await;
    until_count(
        &ben,
        &format!("/sessions/{own}/events"),
        "turn.completed",
        1,
    )
    .await;
    // Ana's chat did not hear of it.
    let hers = call(&ana, "GET", &format!("/sessions/{chat}/history"), None).await;
    assert!(!hers.raw.contains("go on"));

    // Stopped, it is gone for everyone at once.
    let stopped = call(&ana, "DELETE", &path, None).await;
    assert_eq!(stopped.status, 204, "{}", stopped.raw);
    let after = ask(&ben, &row, json!({"q": "read"})).await;
    assert!(matches!(after.status, 404 | 503), "{}", after.raw);
    until("the list is empty", || async {
        listed(&ben).await.is_empty().then_some(())
    })
    .await;
}

#[tokio::test]
async fn only_the_team_reads_it_and_leaving_the_team_ends_it() {
    let cloud = FakeCloud::start().await;
    let ana = person(&cloud, ANA).await;
    let eve = person(&cloud, "eve@example.test").await;
    cloud.set_team(TEAM, &[ANA]);
    let (chat, _ws) = chat_on(&ana, None).await;

    // Somebody outside the team cannot share into it.
    let (foreign, _ws2) = chat_on(&eve, None).await;
    assert_eq!(share(&eve, &foreign).await.status, 404);

    assert_eq!(share(&ana, &chat).await.status, 201);
    let row = online(&ana).await;
    assert_eq!(ask(&ana, &row, json!({"q": "read"})).await.status, 200);
    assert_eq!(ask(&eve, &row, json!({"q": "read"})).await.status, 404);
    // Another key than the computer's own opens nothing.
    let mut forged = row.clone();
    forged["key"] = json!("A".repeat(42) + "E");
    assert_ne!(ask(&ana, &forged, json!({"q": "read"})).await.status, 200);

    // Ana leaves: her computer learns that it shares nothing. A share this
    // young is not dropped at once.
    cloud.set_team(TEAM, &[]);
    assert_eq!(ask(&ana, &row, json!({"q": "read"})).await.status, 404);

    // A chat that is deleted is shared no longer.
    cloud.set_team(TEAM, &[ANA]);
    let (other, _ws3) = chat_on(&ana, None).await;
    assert_eq!(share(&ana, &other).await.status, 201);
    until("both are known", || async {
        (!listed(&ana).await.is_empty()).then_some(())
    })
    .await;
    let gone = call(&ana, "DELETE", &format!("/sessions/{other}"), None).await;
    assert_eq!(gone.status, 204, "{}", gone.raw);
    until("the deleted chat leaves the list", || async {
        listed(&ana).await.is_empty().then_some(())
    })
    .await;
}

async fn hand_over(
    cloud: &FakeCloud,
    daemon: &common::TestDaemon,
    chat: &str,
    to: &[&str],
) -> common::Reply {
    let hands: Vec<String> = to.iter().map(|email| cloud.account_id(email)).collect();
    let path = format!("/sessions/{chat}/share");
    call(
        daemon,
        "POST",
        &path,
        Some(json!({"team_id": TEAM, "hands": hands})),
    )
    .await
}

async fn act(
    daemon: &common::TestDaemon,
    share: &Value,
    token: &Value,
    mut what: Value,
) -> common::Reply {
    what["token"] = token.clone();
    if what["request_id"].is_null() {
        what["request_id"] = json!(rid());
    }
    let body = json!({"team": TEAM, "share": share["id"], "key": share["key"], "question": what});
    call(daemon, "POST", "/cloud/shared-chats/act", Some(body)).await
}

fn of_kind(answer: &Value, kind: &str) -> Vec<Value> {
    let events = answer["events"].as_array().cloned().unwrap_or_default();
    events
        .into_iter()
        .filter(|event| event["type"] == kind)
        .collect()
}

fn times(answer: &Value, words: &str) -> usize {
    texts(answer).iter().filter(|text| *text == words).count()
}

#[tokio::test]
async fn a_teammate_a_chat_is_handed_to_writes_in_it_and_answers_its_app() {
    let cloud = FakeCloud::start().await;
    let ana = person(&cloud, ANA).await;
    let ben = person(&cloud, BEN).await;
    let cat = person(&cloud, "cat@example.test").await;
    cloud.set_team(TEAM, &[ANA, BEN, "cat@example.test"]);
    let (chat, _ws) = chat_on(&ana, Some("approve")).await;

    // Shared first, handed over later: it stays one share.
    let shared = share(&ana, &chat).await;
    assert_eq!(shared.status, 201, "{}", shared.raw);
    assert_eq!(shared.body["share"]["hands"], json!([]));
    let handed = hand_over(&cloud, &ana, &chat, &[BEN]).await;
    assert_eq!(handed.status, 200, "{}", handed.raw);
    assert_eq!(
        handed.body["share"]["id"], shared.body["share"]["id"],
        "one share"
    );
    assert_eq!(handed.body["share"]["hands"][0]["email"], BEN);
    // An app that knows of no hands leaves them alone.
    assert_eq!(share(&ana, &chat).await.body, handed.body);

    let row = online(&ben).await;
    assert_eq!(row["can_reply"], true, "{row}");
    let read = ask(&ben, &row, json!({"q": "read"})).await;
    assert_eq!(read.status, 200, "{}", read.raw);
    let token = read.body["token"].clone();
    assert!(token.is_string(), "{}", read.raw);
    assert_eq!(read.body["chat"]["status"], "idle");

    // Ben writes, and the App asks before it goes on.
    let sent = json!({"do": "send", "text": "tidy the build", "request_id": "one"});
    let done = act(&ben, &row, &token, sent.clone()).await;
    assert_eq!(done.body, json!({"ok": true}), "{}", done.raw);
    let events = format!("/sessions/{chat}/events");
    until_count(&ana, &events, "decision.requested", 1).await;
    until("the list says that it waits", || async {
        online(&cat).await["waiting"].as_bool().filter(|yes| *yes)
    })
    .await;

    // Sent once more by whoever carries it, or by Ben, it is done once.
    assert!(cloud.repeat_last_act().await);
    let again = act(&ben, &row, &token, sent).await;
    assert_eq!(again.body, json!({"ok": true}), "{}", again.raw);
    let read = ask(&ben, &row, json!({"q": "read"})).await;
    assert_eq!(times(&read.body, "tidy the build"), 1, "{}", read.raw);
    let message = &of_kind(&read.body, "message.added")[0]["message"];
    assert_eq!(message["by"], BEN);
    assert_eq!(read.body["chat"]["status"], "waiting");

    // Ben waits in the queue too, and takes it back.
    let queued = json!({"do": "queue", "text": "and then the tests"});
    let queued = act(&ben, &row, &token, queued).await;
    assert_eq!(queued.body["ok"], true, "{}", queued.raw);
    let read = ask(&ben, &row, json!({"q": "read"})).await;
    let item = &read.body["chat"]["queue"][0];
    assert_eq!(
        (item["text"].as_str(), item["by"].as_str()),
        (Some("and then the tests"), Some(BEN))
    );
    let back = json!({"do": "unqueue", "item": item["id"]});
    assert_eq!(act(&ben, &row, &token, back).await.body["ok"], true);

    // A word this computer never gave out counts for nothing, nor does a
    // request of another chat.
    let stale = act(&ben, &row, &json!("old"), json!({"do": "interrupt"})).await;
    assert_eq!(stale.body["code"], "stale", "{}", stale.raw);
    let (private, _ws2) = chat_on(&ana, Some("approve")).await;
    say(&ana, &private, "a private matter").await;
    let private_events = format!("/sessions/{private}/events");
    until_count(&ana, &private_events, "decision.requested", 1).await;
    let decisions = |id: String| {
        let ana = &ana;
        async move {
            let path = format!("/sessions/{id}/decisions");
            call(ana, "GET", &path, None).await.body[0].clone()
        }
    };
    let foreign = decisions(private.clone()).await;
    let no = act(
        &ben,
        &row,
        &token,
        json!({"do": "answer", "decision": foreign["id"], "choice": "allow"}),
    )
    .await;
    assert_eq!(no.body["ok"], false, "{}", no.raw);
    assert_eq!(decisions(private).await["state"], "pending");

    // The request reaches Ben whole, and nobody else.
    let asked = of_kind(&read.body, "decision.requested")[0]["decision"].clone();
    assert_eq!(asked["id"], decisions(chat.clone()).await["id"]);
    let others = ask(&cat, &row, json!({"q": "read"})).await;
    assert_eq!(others.status, 200, "{}", others.raw);
    assert!(of_kind(&others.body, "decision.requested").is_empty());
    assert!(others.body["token"].is_null() && others.body["chat"].is_null());
    assert!(!others.raw.contains(BEN), "{}", others.raw);
    let refused = act(&cat, &row, &token, json!({"do": "interrupt"})).await;
    assert_eq!(refused.status, 403, "{}", refused.raw);

    let yes = act(
        &ben,
        &row,
        &token,
        json!({"do": "answer", "decision": asked["id"], "choice": "allow"}),
    )
    .await;
    assert_eq!(yes.body["ok"], true, "{}", yes.raw);
    until_count(&ana, &events, "turn.completed", 1).await;
    let read = ask(&ben, &row, json!({"q": "read"})).await;
    assert_eq!(
        of_kind(&read.body, "decision.responded")[0]["by"],
        BEN,
        "{}",
        read.raw
    );

    // A chat that stopped starts again for Ben.
    let path = format!("/sessions/{chat}/stop");
    let stopped = call(&ana, "POST", &path, Some(json!({"request_id": rid()}))).await;
    assert_eq!(stopped.status, 200, "{}", stopped.raw);
    let more = json!({"do": "send", "text": "once more"});
    let more = act(&ben, &row, &token, more).await;
    assert_eq!(more.body["ok"], true, "{}", more.raw);
    until_count(&ana, &events, "decision.requested", 2).await;

    // Taken back, it is over at once. Ben still reads as the team does.
    let back = hand_over(&cloud, &ana, &chat, &[]).await;
    assert_eq!(back.status, 200, "{}", back.raw);
    assert_eq!(back.body["share"]["hands"], json!([]));
    let late = act(
        &ben,
        &row,
        &token,
        json!({"do": "send", "text": "one last thing"}),
    )
    .await;
    assert_eq!(late.status, 403, "{}", late.raw);
    let read = ask(&ben, &row, json!({"q": "read"})).await;
    assert_eq!(read.status, 200, "{}", read.raw);
    assert!(read.body["token"].is_null());
    assert!(of_kind(&read.body, "decision.requested").is_empty());
}

#[tokio::test]
async fn an_older_cloud_shares_a_chat_and_hands_none_over() {
    let cloud = FakeCloud::start().await;
    cloud.forget_hands();
    let ana = person(&cloud, ANA).await;
    let ben = person(&cloud, BEN).await;
    cloud.set_team(TEAM, &[ANA, BEN]);
    let (chat, _ws) = chat_on(&ana, None).await;

    let refused = hand_over(&cloud, &ana, &chat, &[BEN]).await;
    assert_eq!(refused.status, 502, "{}", refused.raw);
    assert_eq!(refused.body["code"], "cloud_old");
    let shown = call(&ana, "GET", &format!("/sessions/{chat}/share"), None).await;
    assert!(shown.body["share"].is_null(), "{}", shown.raw);

    assert_eq!(hand_over(&cloud, &ana, &chat, &[]).await.status, 201);
    let row = online(&ben).await;
    let read = ask(&ben, &row, json!({"q": "read"})).await;
    assert_eq!(read.status, 200, "{}", read.raw);
    assert!(read.body["token"].is_null());
}

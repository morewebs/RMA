//! Machine MCP end to end: a signed-in desktop turns it on, and calls arrive
//! over the relay from the gateway's own device, as the hosted link sends
//! them.

mod common;

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use common::cloud::{config, device, sees, sign_in, until};
use common::{Reply, TestDaemon, call, start_embedded};
use fake_cloud::FakeCloud;
use fake_cloud::mcp::OldGateway;
use futures_util::future::BoxFuture;
use openremote_cloud::rpc::{Request, Response};
use openremote_cloud::{Cloud, CloudHost, PeerContext};
use openremote_core::DeviceId;
use serde_json::{Value, json};

const USER: &str = "user@example.test";

/// The gateway's device answers nothing and acts on nothing by itself.
struct Quiet;

impl CloudHost for Quiet {
    fn dispatch(&self, _: PeerContext, _: Request) -> BoxFuture<'static, Response> {
        Box::pin(std::future::ready(Response::json(404, &json!({}))))
    }
    fn note(&self, _: PeerContext, _: Value) {}
    fn linked(&self, _: DeviceId) {}
    fn online(&self, _: DeviceId) {}
    fn revoked(&self) {}
}

/// The gateway's end of the relay.
#[derive(Clone)]
struct Gateway {
    cloud: Arc<Cloud>,
    computer: DeviceId,
    _dir: Arc<tempfile::TempDir>,
}

impl Gateway {
    async fn join(cloud: &FakeCloud, computer: &str) -> Self {
        let dir = Arc::new(tempfile::tempdir().unwrap());
        let gateway = Cloud::open(config(cloud, "gateway"), dir.path());
        gateway
            .enroll(&cloud.bridge_code(USER))
            .await
            .expect("the gateway's device joins");
        gateway.start(Arc::new(Quiet));
        let this = Self {
            cloud: gateway,
            computer: DeviceId::parse(computer).unwrap(),
            _dir: dir,
        };
        until("the gateway reaches the computer", || async {
            this.try_post("/machine-mcp/describe", json!({})).await
        })
        .await;
        this
    }

    async fn try_post(&self, path: &str, body: Value) -> Option<(u16, Value)> {
        let request = Request {
            method: "POST".into(),
            path: path.into(),
            content_type: Some("application/json".into()),
            body: body.to_string().into_bytes(),
        };
        let mesh = self.cloud.mesh()?;
        let answer = mesh
            .request(self.computer, request, Duration::from_secs(60))
            .await
            .ok()?;
        let body = serde_json::from_slice(&answer.body).unwrap_or(Value::Null);
        Some((answer.status, body))
    }

    async fn post(&self, path: &str, body: Value) -> (u16, Value) {
        self.try_post(path, body).await.expect("an answer")
    }

    async fn describe(&self, endpoint: &str) -> (u16, Value) {
        self.post("/machine-mcp/describe", json!({"endpoint_id": endpoint}))
            .await
    }

    async fn call(&self, endpoint: &str, id: &str, tool: &str, arguments: Value) -> (u16, Value) {
        let agent = json!({"id": "agent-1", "name": "Claude"});
        self.call_as(agent, endpoint, id, tool, arguments).await
    }

    async fn call_as(
        &self,
        agent: Value,
        endpoint: &str,
        id: &str,
        tool: &str,
        arguments: Value,
    ) -> (u16, Value) {
        self.post(
            "/machine-mcp/call",
            json!({
                "endpoint_id": endpoint, "call_id": id, "agent": agent,
                "tool": tool, "arguments": arguments,
            }),
        )
        .await
    }
}

/// One conversation of an app, as the gateway names both.
fn agent(client_id: &str, session: &str) -> Value {
    let key: String =
        openremote_cloud::sha256(format!("machine-mcp-agent\0{client_id}\0").as_bytes())
            .iter()
            .take(16)
            .map(|byte| format!("{byte:02x}"))
            .collect();
    json!({"id": format!("{key}-{session}"), "client": key, "name": client_id})
}

fn text(answer: &Value) -> &str {
    answer["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or_else(|| panic!("no text in {answer}"))
}

fn names(described: &Value) -> Vec<&str> {
    described["tools"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|t| t["name"].as_str())
        .collect()
}

/// The tool that runs commands goes by its shell's name.
fn shell(described: &Value) -> String {
    names(described)
        .into_iter()
        .find(|n| matches!(*n, "Bash" | "PowerShell"))
        .expect("a tool that runs commands")
        .to_string()
}

/// A command that leaves a file behind unless it is stopped first.
fn slow_command(dir: &Path, seconds: u32) -> Value {
    json!({
        "command": format!("sleep {seconds}; echo done > finished.txt"),
        "cwd": dir.to_str().unwrap(),
    })
}

async fn turn_on(daemon: &TestDaemon, allow: bool) -> Reply {
    call(
        daemon,
        "POST",
        "/machine-mcp/turn-on",
        Some(json!({"allow_cloud_features": allow})),
    )
    .await
}

async fn page(daemon: &TestDaemon) -> Value {
    let page = call(daemon, "GET", "/machine-mcp", None).await;
    assert_eq!(page.status, 200, "{}", page.raw);
    page.body
}

/// A desktop with Machine MCP on, the gateway linked to it, and its link.
async fn switched_on(cloud: &FakeCloud) -> (TestDaemon, String, Gateway, String) {
    let (desk, id) = device(cloud, "desk").await;
    let on = turn_on(&desk, true).await;
    assert_eq!(on.status, 200, "{}", on.raw);
    let endpoint = on.body["endpoint"]["id"].as_str().unwrap().to_string();
    let gateway = Gateway::join(cloud, &id).await;
    (desk, id, gateway, endpoint)
}

#[tokio::test]
async fn an_agent_works_on_a_desktop_through_its_link() {
    let cloud = FakeCloud::start().await;
    let (desk, id, gateway, endpoint) = switched_on(&cloud).await;
    // It is a desktop still: turning this on opens nothing else here.
    until("the desk knows its kind", || {
        sees(&desk, &id, "kind", json!("desktop"))
    })
    .await;

    let (status, described) = gateway.describe(&endpoint).await;
    assert_eq!(status, 200, "{described}");
    assert_eq!(described["computer"], "desk");
    assert_eq!(described["platform"], std::env::consts::OS);
    assert!(!described["instructions"].as_str().unwrap().is_empty());
    let shell = shell(&described);
    for tool in ["OpenProject", "Read", "Edit", "TaskOutput"] {
        assert!(names(&described).contains(&tool), "{tool} is offered");
    }

    let work = tempfile::tempdir().unwrap();
    let file = work.path().join("notes.txt");
    let (status, wrote) = gateway
        .call(
            &endpoint,
            "w1",
            "Write",
            json!({"file_path": file.to_str().unwrap(), "content": "hello\n"}),
        )
        .await;
    assert_eq!(status, 200, "{wrote}");
    assert_eq!(wrote["call_id"], "w1");
    assert_ne!(wrote["result"]["isError"], true, "{wrote}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "hello\n");

    let (_, ran) = gateway
        .call(
            &endpoint,
            "b1",
            &shell,
            json!({"command": "echo from-the-shell"}),
        )
        .await;
    assert!(text(&ran).contains("from-the-shell"), "{ran}");

    // The sign-in tokens beside the daemon are not a file tool's to read.
    let token = desk.data_dir().join("token");
    let (_, refused) = gateway
        .call(
            &endpoint,
            "r1",
            "Read",
            json!({"file_path": token.to_str().unwrap()}),
        )
        .await;
    assert_eq!(refused["result"]["isError"], true, "{refused}");
    assert!(!refused.to_string().contains(&desk.token));

    let listed = page(&desk).await["activity"].clone();
    let tools: Vec<_> = listed
        .as_array()
        .unwrap()
        .iter()
        .map(|e| &e["tool"])
        .collect();
    assert_eq!(tools, [&json!("Read"), &json!(shell), &json!("Write")]);
    assert_eq!(listed[0]["status"], "failed");
    assert_eq!(
        listed[2]["agent"],
        json!({"id": "agent-1", "name": "Claude"})
    );

    // The gateway still drives nothing that takes a machine.
    let mesh = gateway.cloud.mesh().unwrap();
    let dirs = mesh
        .request(
            gateway.computer,
            Request {
                method: "GET".into(),
                path: "/fs/dirs".into(),
                content_type: None,
                body: Vec::new(),
            },
            Duration::from_secs(10),
        )
        .await
        .unwrap();
    assert_eq!(dirs.status, 409);
}

#[tokio::test]
async fn only_the_gateway_only_while_on_and_only_through_this_link() {
    let cloud = FakeCloud::start().await;
    let (desk, id, gateway, endpoint) = switched_on(&cloud).await;
    let (other, _) = device(&cloud, "laptop").await;
    until("the laptop sees the desk", || {
        sees(&other, &id, "online", json!(true))
    })
    .await;

    // Another of the user's own devices, with everything else right.
    for route in ["describe", "call", "cancel"] {
        let asked = call(
            &other,
            "POST",
            &format!("/devices/{id}/machine-mcp/{route}"),
            Some(json!({
                "endpoint_id": endpoint, "call_id": "x",
                "agent": {"id": "a"}, "tool": "Glob", "arguments": {"pattern": "*"},
            })),
        )
        .await;
        assert_eq!(asked.status, 403, "{route}: {}", asked.raw);
        assert_ne!(asked.body["code"], "machine_mcp_off", "{route}");
    }

    // The owner's routes answer neither of them.
    for (method, route) in [
        ("GET", "/machine-mcp"),
        ("POST", "/machine-mcp/turn-on"),
        ("POST", "/machine-mcp/turn-off"),
        ("PUT", "/machine-mcp/settings"),
        ("POST", "/machine-mcp/new-link"),
        ("POST", "/machine-mcp/agents/disconnect"),
        ("POST", "/machine-mcp/tasks/t1/stop"),
        ("POST", "/machine-mcp/stop-all"),
        ("GET", "/machine-mcp/activity/a1"),
        ("POST", "/machine-mcp/activity/a1/undo"),
    ] {
        let body = json!({"access": "full", "client_id": "c"});
        let from_laptop = call(
            &other,
            method,
            &format!("/devices/{id}{route}"),
            Some(body.clone()),
        )
        .await;
        assert_eq!(from_laptop.status, 403, "{method} {route}");
        let request = Request {
            method: method.into(),
            path: route.into(),
            content_type: Some("application/json".into()),
            body: body.to_string().into_bytes(),
        };
        let from_gateway = gateway
            .cloud
            .mesh()
            .unwrap()
            .request(gateway.computer, request, Duration::from_secs(10))
            .await
            .unwrap();
        assert_eq!(from_gateway.status, 403, "{method} {route}");
    }

    let (status, wrong) = gateway.describe("another-link").await;
    assert_eq!((status, &wrong["code"]), (403, &json!("wrong_endpoint")));

    // The console serves the gateway's routes too, and answers nobody there.
    let local = call(
        &desk,
        "POST",
        "/machine-mcp/describe",
        Some(json!({"endpoint_id": endpoint})),
    )
    .await;
    assert_eq!(local.status, 403, "{}", local.raw);

    // Blocked by the owner's own list of devices.
    let trust = |denied: Value| {
        let policy = json!({"allow_remote_control": true, "denied_remote_peers": denied});
        async { call(&desk, "PUT", "/cloud/trust", Some(policy)).await }
    };
    let bridge = gateway.cloud.device_id().unwrap().to_string();
    assert_eq!(trust(json!([bridge])).await.status, 200);
    let (status, denied) = gateway.describe(&endpoint).await;
    assert_eq!((status, &denied["code"]), (403, &json!("device_denied")));
    assert_eq!(trust(json!([])).await.status, 200);
    assert_eq!(gateway.describe(&endpoint).await.0, 200);

    let off = call(&desk, "POST", "/machine-mcp/turn-off", None).await;
    assert_eq!(off.status, 200, "{}", off.raw);
    assert_eq!(off.body["enabled"], false);
    let (status, refused) = gateway.describe(&endpoint).await;
    assert_eq!((status, &refused["code"]), (403, &json!("machine_mcp_off")));
    until("the gateway hears that the link is off", || async {
        (!cloud.mcp_endpoints()[0].enabled).then_some(())
    })
    .await;
}

#[tokio::test]
async fn a_command_ends_with_its_call_and_with_the_switch() {
    let cloud = FakeCloud::start().await;
    let (desk, _, gateway, endpoint) = switched_on(&cloud).await;
    let shell = shell(&gateway.describe(&endpoint).await.1);
    let work = tempfile::tempdir().unwrap();

    let start = |call_id: &'static str| {
        let (gateway, endpoint, shell) = (gateway.clone(), endpoint.clone(), shell.clone());
        let arguments = slow_command(work.path(), 6);
        tokio::spawn(async move { gateway.call(&endpoint, call_id, &shell, arguments).await })
    };
    let one_runs = || async {
        let page = page(&desk).await;
        (page["activity"][0]["status"] == "running" && page["tasks"][0]["running"] == true)
            .then_some(())
    };

    // A cancel can overtake its call.
    let early = json!({"endpoint_id": endpoint, "call_id": "c0", "agent": {"id": "agent-1"}});
    gateway.post("/machine-mcp/cancel", early).await;
    let made = work.path().join("early.txt");
    let (_, stopped) = gateway
        .call(
            &endpoint,
            "c0",
            "Write",
            json!({"file_path": made.to_str().unwrap(), "content": "x"}),
        )
        .await;
    assert_eq!(stopped["result"]["isError"], true, "{stopped}");
    assert!(!made.exists(), "a cancelled call ran");

    let cancelled = start("c1");
    until("the first command runs", one_runs).await;
    let cancel = |agent: &'static str| {
        gateway.post(
            "/machine-mcp/cancel",
            json!({"endpoint_id": endpoint, "call_id": "c1", "agent": {"id": agent}}),
        )
    };
    let (_, others) = cancel("agent-2").await;
    assert_eq!(others["cancelled"], false, "another agent's call");
    let (_, own) = cancel("agent-1").await;
    assert_eq!(own["cancelled"], true);
    cancelled.await.unwrap();
    assert_eq!(page(&desk).await["activity"][0]["status"], "stopped");

    let cut_off = start("c2");
    until("the second command runs", one_runs).await;
    // With no gateway to tell, off is still off.
    cloud.set_mcp_down(true);
    let off = call(&desk, "POST", "/machine-mcp/turn-off", None).await;
    assert_eq!(off.status, 200, "{}", off.raw);
    assert_eq!(off.body["enabled"], false);
    assert_eq!(off.body["tasks"], json!([]));
    cut_off.await.unwrap();
    assert_eq!(
        gateway.describe(&endpoint).await.1["code"],
        "machine_mcp_off"
    );
    tokio::time::sleep(Duration::from_secs(7)).await;
    assert!(
        !work.path().join("finished.txt").exists(),
        "a stopped command went on"
    );
}

#[tokio::test]
async fn taking_commands_away_stops_the_ones_running() {
    let cloud = FakeCloud::start().await;
    let (desk, _, gateway, endpoint) = switched_on(&cloud).await;
    let shell = shell(&gateway.describe(&endpoint).await.1);
    let work = tempfile::tempdir().unwrap();
    let mut arguments = slow_command(work.path(), 4);
    arguments["run_in_background"] = json!(true);
    let (status, started) = gateway.call(&endpoint, "c1", &shell, arguments).await;
    assert_eq!(status, 200, "{started}");
    let before = page(&desk).await;
    assert_eq!(before["tasks"][0]["running"], true);
    assert_eq!(before["activity"][0]["task_id"], before["tasks"][0]["id"]);

    let folder = work.path().to_str().unwrap();
    let changed = call(
        &desk,
        "PUT",
        "/machine-mcp/settings",
        Some(json!({"access": "read", "start_in": folder})),
    )
    .await;
    assert_eq!(changed.status, 200, "{}", changed.raw);
    assert_eq!(changed.body["access"], "read");
    assert_eq!(changed.body["start_in"], folder);
    assert_eq!(changed.body["tasks"], json!([]));

    let (_, described) = gateway.describe(&endpoint).await;
    assert_eq!(names(&described), ["OpenProject", "Read", "Glob", "Grep"]);
    let (_, refused) = gateway
        .call(&endpoint, "c2", &shell, json!({"command": "echo no"}))
        .await;
    assert_eq!(refused["result"]["isError"], true, "{refused}");
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert!(!work.path().join("finished.txt").exists());

    for (body, code) in [
        (json!({"access": "root"}), "bad_access"),
        (json!({"start_in": "not/a/full/path"}), "bad_folder"),
        (json!({"start_in": 7}), "bad_folder"),
    ] {
        let refused = call(&desk, "PUT", "/machine-mcp/settings", Some(body)).await;
        assert_eq!((refused.status, &refused.body["code"]), (400, &json!(code)));
    }
    let reset = call(
        &desk,
        "PUT",
        "/machine-mcp/settings",
        Some(json!({"start_in": null})),
    )
    .await;
    assert_eq!(reset.body["start_in"], Value::Null);
    assert_eq!(reset.body["access"], "read", "what was not sent is kept");
}

#[tokio::test]
async fn a_start_folder_that_is_gone_stops_new_calls_and_no_repeats() {
    let cloud = FakeCloud::start().await;
    let (desk, _, gateway, endpoint) = switched_on(&cloud).await;
    let work = tempfile::tempdir().unwrap();
    let start = work.path().join("start");
    std::fs::create_dir(&start).unwrap();
    let chosen = call(
        &desk,
        "PUT",
        "/machine-mcp/settings",
        Some(json!({"start_in": start.to_str().unwrap()})),
    )
    .await;
    assert_eq!(chosen.status, 200, "{}", chosen.raw);
    let write = |id: &'static str, path: &str| {
        let arguments = json!({"file_path": path, "content": "x"});
        gateway.call(&endpoint, id, "Write", arguments)
    };
    let elsewhere = work.path().join("a.txt");
    let (_, first) = write("w1", elsewhere.to_str().unwrap()).await;
    assert_ne!(first["result"]["isError"], true, "{first}");

    std::fs::remove_dir(&start).unwrap();
    let (_, repeat) = write("w1", elsewhere.to_str().unwrap()).await;
    assert_eq!(repeat, first, "the same call is not made twice");
    let (status, refused) = write("w2", "b.txt").await;
    assert_eq!(status, 200, "{refused}");
    assert_eq!(refused["result"]["isError"], true, "{refused}");
    assert!(
        text(&refused).starts_with("Nothing was done")
            && text(&refused).contains("in RMA on that computer, under Settings, Machine MCP"),
        "{refused}"
    );

    std::fs::create_dir(&start).unwrap();
    assert_eq!(write("w2", "b.txt").await.1, refused, "a repeat of it");
    assert!(!start.join("b.txt").exists());
    let (_, again) = write("w3", "b.txt").await;
    assert_ne!(again["result"]["isError"], true, "{again}");
    assert!(start.join("b.txt").exists());
}

/// A process that is dead but that its parent, which got away, never collects
/// counts as one that will not end.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_command_that_will_not_end_is_not_called_ended() {
    let cloud = FakeCloud::start().await;
    let (desk, _, gateway, endpoint) = switched_on(&cloud).await;
    let shell = shell(&gateway.describe(&endpoint).await.1);
    let work = tempfile::tempdir().unwrap();
    let perl = "if (!fork) { sleep 300; exit } setsid(); open(F, '>', 'ready'); close F; \
                select(undef, undef, undef, 0.1) until -e 'release'";
    let command = format!("perl -MPOSIX -e \"{perl}\" > /dev/null 2>&1; true");
    let (_, started) = gateway
        .call(
            &endpoint,
            "c1",
            &shell,
            json!({"command": command, "cwd": work.path().to_str().unwrap(), "run_in_background": true}),
        )
        .await;
    assert_ne!(started["result"]["isError"], true, "{started}");
    until("the parent got away", || async {
        work.path().join("ready").exists().then_some(())
    })
    .await;
    let id = page(&desk).await["tasks"][0]["id"].clone();
    let stop = format!("/machine-mcp/tasks/{}/stop", id.as_str().unwrap());

    let stopped = call(&desk, "POST", &stop, None).await;
    assert_eq!(
        (stopped.status, &stopped.body["code"]),
        (409, &json!("still_running")),
        "{}",
        stopped.raw
    );
    assert_eq!(page(&desk).await["tasks"][0]["running"], true);
    let all = call(&desk, "POST", "/machine-mcp/stop-all", None).await;
    assert_eq!(all.body["stopped"], false, "{}", all.raw);

    std::fs::write(work.path().join("release"), "").unwrap();
    idle(&desk).await;
    assert_eq!(call(&desk, "POST", &stop, None).await.status, 404);
    let all = call(&desk, "POST", "/machine-mcp/stop-all", None).await;
    assert_eq!(all.body["stopped"], true, "{}", all.raw);
}

#[tokio::test]
async fn the_owner_puts_a_file_back_unless_it_changed_since() {
    let cloud = FakeCloud::start().await;
    let (desk, _, gateway, endpoint) = switched_on(&cloud).await;
    let work = tempfile::tempdir().unwrap();
    let file = work.path().join("a.txt");
    let path = file.to_str().unwrap();
    std::fs::write(&file, "one\r\ntwo\r\n").unwrap();

    gateway
        .call(&endpoint, "r", "Read", json!({"file_path": path}))
        .await;
    let edit = |id: &'static str, old: &'static str, new: &'static str| {
        gateway.call(
            &endpoint,
            id,
            "Edit",
            json!({"file_path": path, "old_string": old, "new_string": new}),
        )
    };
    let (_, first) = edit("e1", "two", "2").await;
    assert_ne!(first["result"]["isError"], true, "{first}");
    edit("e2", "one", "1").await;
    assert_eq!(std::fs::read(&file).unwrap(), b"1\r\n2\r\n");

    let listed = page(&desk).await["activity"].clone();
    let entry = |n: usize| listed[n]["id"].as_str().unwrap().to_string();
    let (second, first) = (entry(0), entry(1));
    let detail = call(
        &desk,
        "GET",
        &format!("/machine-mcp/activity/{first}"),
        None,
    )
    .await;
    assert_eq!(detail.body["undo"], "available", "{}", detail.raw);
    let diff = detail.body["diff"].as_str().unwrap();
    assert!(diff.contains("-two") && diff.contains("+2"), "{diff}");

    let undo = |id: String| {
        let desk = &desk;
        async move {
            call(
                desk,
                "POST",
                &format!("/machine-mcp/activity/{id}/undo"),
                None,
            )
            .await
        }
    };
    let early = undo(first.clone()).await;
    assert_eq!(
        (early.status, &early.body["code"]),
        (409, &json!("changed_since"))
    );
    assert_eq!(
        std::fs::read(&file).unwrap(),
        b"1\r\n2\r\n",
        "left as it is"
    );
    let undone = undo(second.clone()).await;
    assert_eq!(undone.status, 200, "{}", undone.raw);
    assert_eq!(undone.body["undo"], "undone");
    assert_eq!(
        undo(first).await.status,
        200,
        "now it is as that edit left it"
    );
    assert_eq!(std::fs::read(&file).unwrap(), b"one\r\ntwo\r\n");
    assert_eq!(undo(second).await.body["code"], "already_undone");
    assert_eq!(undo("nothing".into()).await.status, 404);

    // Undoing a file the agent made takes it away again.
    let made = work.path().join("new.txt");
    gateway
        .call(
            &endpoint,
            "w",
            "Write",
            json!({"file_path": made.to_str().unwrap(), "content": "x"}),
        )
        .await;
    let id = page(&desk).await["activity"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(undo(id).await.status, 200);
    assert!(!made.exists());
}

#[tokio::test]
async fn turning_on_asks_before_it_gives_up_end_to_end_only() {
    let cloud = FakeCloud::start().await;
    let (desk, id) = device(&cloud, "desk").await;
    let account = cloud.account_id(USER);

    let before = page(&desk).await;
    assert_eq!(before["enabled"], false);
    assert_eq!(before["access"], "full");
    assert_eq!(before["cloud"]["can_manage"], true);
    assert_eq!(before["cloud"]["privacy_mode"], "e2ee");
    assert!(before.get("endpoint").is_none());

    let asked = turn_on(&desk, false).await;
    assert_eq!(
        (asked.status, &asked.body["code"]),
        (409, &json!("cloud_features_required"))
    );
    assert_eq!(cloud.privacy_mode(&account), "e2ee");
    assert!(cloud.mcp_endpoints().is_empty());

    let on = turn_on(&desk, true).await;
    assert_eq!(on.status, 200, "{}", on.raw);
    assert_eq!(on.body["enabled"], true);
    assert_eq!(on.body["cloud"]["privacy_mode"], "cloud_features");
    let made = cloud.mcp_endpoints();
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].device_id.as_deref(), Some(id.as_str()));
    assert_eq!(
        on.body["endpoint"]["url"],
        format!("{}{}", cloud.base, made[0].path())
    );
    assert_eq!(on.body["endpoint"]["state"], "on");

    // Again, and after an off: the same link.
    assert_eq!(turn_on(&desk, false).await.status, 200);
    call(&desk, "POST", "/machine-mcp/turn-off", None).await;
    let again = turn_on(&desk, false).await;
    assert_eq!(again.body["enabled"], true, "{}", again.raw);
    assert_eq!(again.body["endpoint"]["id"], json!(made[0].id));
    assert_eq!(cloud.mcp_endpoints().len(), 1);
    assert!(cloud.mcp_endpoints()[0].enabled);

    // A new link, and the old one is gone everywhere.
    let renewed = call(&desk, "POST", "/machine-mcp/new-link", None).await;
    assert_eq!(renewed.status, 200, "{}", renewed.raw);
    assert_eq!(renewed.body["enabled"], true);
    assert_ne!(renewed.body["endpoint"]["id"], json!(made[0].id));
    let left = cloud.mcp_endpoints();
    assert_eq!(left.len(), 1);
    assert_eq!(renewed.body["endpoint"]["id"], json!(left[0].id));
}

#[tokio::test]
async fn an_old_gateway_is_named_and_costs_nothing() {
    let cloud = FakeCloud::start().await;
    let (desk, _) = device(&cloud, "desk").await;
    let account = cloud.account_id(USER);

    cloud.set_old_gateway(Some(OldGateway::RefusesBody));
    let refused = turn_on(&desk, true).await;
    assert_eq!(
        (refused.status, &refused.body["code"]),
        (502, &json!("gateway_too_old"))
    );
    assert_eq!(cloud.privacy_mode(&account), "e2ee", "nothing was given up");

    cloud.set_privacy_mode(&account, "cloud_features");
    cloud.set_old_gateway(Some(OldGateway::IgnoresKind));
    let ignored = turn_on(&desk, true).await;
    assert_eq!(
        (ignored.status, &ignored.body["code"]),
        (502, &json!("gateway_too_old"))
    );
    assert!(
        cloud.mcp_endpoints().is_empty(),
        "the ordinary link it made is taken away again"
    );
    assert_eq!(page(&desk).await["enabled"], false);
}

#[tokio::test]
async fn a_failure_halfway_leaves_it_off_and_the_next_try_finishes() {
    let cloud = FakeCloud::start().await;
    let (desk, _, gateway, endpoint) = switched_on(&cloud).await;

    cloud.set_mcp_down(true);
    let page_now = page(&desk).await;
    assert_eq!(
        page_now["enabled"], true,
        "the page answers from what it has"
    );

    let failed = call(&desk, "POST", "/machine-mcp/new-link", None).await;
    assert_eq!(failed.status, 503, "{}", failed.raw);
    // The old link stopped here although nobody could be told.
    assert_eq!(page(&desk).await["enabled"], false);
    assert_eq!(gateway.describe(&endpoint).await.0, 403);
    assert_eq!(cloud.mcp_endpoints()[0].id, endpoint);

    cloud.set_mcp_down(false);
    let on = turn_on(&desk, false).await;
    assert_eq!(on.status, 200, "{}", on.raw);
    let left = cloud.mcp_endpoints();
    assert_eq!(left.len(), 1);
    assert_ne!(left[0].id, endpoint, "the link given up does not come back");
    assert_eq!(gateway.describe(&left[0].id).await.0, 200);
}

#[tokio::test]
async fn connected_agents_are_listed_and_disconnected() {
    let cloud = FakeCloud::start().await;
    let (desk, _) = device(&cloud, "desk").await;
    let on = turn_on(&desk, true).await;
    let endpoint = on.body["endpoint"]["id"].as_str().unwrap();
    let odd = "https://claude.ai/oauth/client?a=1&b=2";
    cloud.add_mcp_client(endpoint, odd, "Claude");
    cloud.add_mcp_client(endpoint, "mcp_dcr_1", "Cursor");
    // A change here makes the page ask again.
    turn_on(&desk, false).await;
    let agents = page(&desk).await["agents"].clone();
    assert_eq!(agents[0]["name"], "Claude", "{agents}");
    assert!(
        agents[0]["last_seen_at"].as_i64().unwrap() > 1_000_000_000_000,
        "milliseconds, like every other time on the page"
    );

    let gone = call(
        &desk,
        "POST",
        "/machine-mcp/agents/disconnect",
        Some(json!({"client_id": odd})),
    )
    .await;
    assert_eq!(gone.status, 200, "{}", gone.raw);
    let agents = page(&desk).await["agents"].clone();
    assert_eq!(agents.as_array().unwrap().len(), 1);
    assert_eq!(agents[0]["client_id"], "mcp_dcr_1");
}

#[tokio::test]
async fn it_is_off_for_another_account_and_not_there_on_a_phone() {
    let cloud = FakeCloud::start().await;
    let (desk, _) = device(&cloud, "desk").await;
    assert_eq!(turn_on(&desk, true).await.status, 200);

    call(&desk, "POST", "/cloud/signout", None).await;
    let out = page(&desk).await;
    assert_eq!(out["enabled"], false);
    assert_eq!(out["cloud"]["can_manage"], false);
    let refused = turn_on(&desk, true).await;
    assert_eq!(
        (refused.status, &refused.body["code"]),
        (401, &json!("signed_out"))
    );

    cloud.set_user("somebody@example.test");
    let signed_in = tokio::time::timeout(Duration::from_secs(20), sign_in(&desk)).await;
    // The registry may refuse a computer that already belongs to somebody.
    // Whoever is signed in now, the switch of the first account is not on.
    let _ = signed_in;
    let page_now = page(&desk).await;
    assert_eq!(page_now["enabled"], false);
    assert!(page_now.get("endpoint").is_none(), "{page_now}");

    let mut phone = config(&cloud, "phone");
    phone.platform = "android".into();
    let (phone, _app) = start_embedded(phone).await;
    for (method, path) in [("GET", "/machine-mcp"), ("POST", "/machine-mcp/turn-on")] {
        let answer = call(&phone, method, path, Some(json!({}))).await;
        assert_eq!(
            (answer.status, &answer.body["code"]),
            (404, &json!("not_available")),
            "{method} {path}"
        );
    }
}

/// A command that runs until it is stopped, in the background.
async fn long_command(gateway: &Gateway, endpoint: &str, agent: Value, id: &str, shell: &str) {
    let arguments = json!({"command": "sleep 300", "run_in_background": true});
    let (status, started) = gateway.call_as(agent, endpoint, id, shell, arguments).await;
    assert_eq!(status, 200, "{started}");
    assert_ne!(started["result"]["isError"], true, "{started}");
}

/// The page once nothing runs any more.
async fn idle(daemon: &TestDaemon) -> Value {
    until("every command is gone", || async {
        let page = page(daemon).await;
        (page["tasks"] == json!([])).then_some(page)
    })
    .await
}

#[tokio::test]
async fn leaving_the_account_stops_what_agents_run() {
    for removed in [false, true] {
        let cloud = FakeCloud::start().await;
        let (desk, id, gateway, endpoint) = switched_on(&cloud).await;
        let shell = shell(&gateway.describe(&endpoint).await.1);
        long_command(&gateway, &endpoint, agent("app", "1"), "c1", &shell).await;
        assert_eq!(page(&desk).await["tasks"][0]["running"], true);

        if removed {
            cloud.remove_device(&id);
        } else {
            let out = call(&desk, "POST", "/cloud/signout", None).await;
            assert_eq!(out.status, 200, "{}", out.raw);
        }
        let after = idle(&desk).await;
        assert_eq!(after["enabled"], false);
        assert_eq!(after["activity"][0]["status"], "stopped");
    }
}

#[tokio::test]
async fn disconnecting_an_app_stops_its_commands_and_no_others() {
    let cloud = FakeCloud::start().await;
    let (desk, _, gateway, endpoint) = switched_on(&cloud).await;
    let shell = shell(&gateway.describe(&endpoint).await.1);
    cloud.add_mcp_client(&endpoint, "claude", "Claude");
    cloud.add_mcp_client(&endpoint, "cursor", "Cursor");
    for (client, session, id) in [
        ("claude", "1", "c1"),
        ("claude", "2", "c2"),
        ("cursor", "1", "c3"),
    ] {
        long_command(&gateway, &endpoint, agent(client, session), id, &shell).await;
    }
    assert_eq!(page(&desk).await["tasks"].as_array().unwrap().len(), 3);

    let gone = call(
        &desk,
        "POST",
        "/machine-mcp/agents/disconnect",
        Some(json!({"client_id": "claude"})),
    )
    .await;
    assert_eq!(gone.status, 200, "{}", gone.raw);
    let left = page(&desk).await["tasks"].clone();
    assert_eq!(left.as_array().unwrap().len(), 1, "{left}");
    assert_eq!(left[0]["agent_name"], "cursor");
    call(&desk, "POST", "/machine-mcp/stop-all", None).await;
    idle(&desk).await;
}

#[tokio::test]
async fn an_app_is_listed_soon_after_its_first_call() {
    let cloud = FakeCloud::start().await;
    let (desk, _, gateway, endpoint) = switched_on(&cloud).await;
    // The page asks the gateway again after ten seconds anyway. A slow
    // computer can take that long by itself, so it gets more than one go.
    for round in 0..4 {
        let looked = std::time::Instant::now();
        page(&desk).await;
        let client = format!("app-{round}");
        cloud.add_mcp_client(&endpoint, &client, &client);
        gateway
            .call_as(
                agent(&client, "1"),
                &endpoint,
                &client,
                "Glob",
                json!({"pattern": "no-such-file", "path": desk.data_dir().parent()}),
            )
            .await;
        until("the app is listed", || async {
            let agents = page(&desk).await["agents"].clone();
            let mut listed = agents.as_array()?.iter();
            listed.any(|a| a["client_id"] == client).then_some(())
        })
        .await;
        if looked.elapsed() < Duration::from_secs(8) {
            return;
        }
    }
    panic!("an app is listed only when the page asks again by itself");
}

#[tokio::test]
async fn a_long_commands_entry_has_all_it_printed() {
    let cloud = FakeCloud::start().await;
    let (desk, _, gateway, endpoint) = switched_on(&cloud).await;
    let shell = shell(&gateway.describe(&endpoint).await.1);
    let work = tempfile::tempdir().unwrap();
    // It goes on when the test says so.
    let command = if shell == "Bash" {
        "echo first; until [ -f go ]; do sleep 0.2; done; echo last"
    } else {
        "echo first; while (-not (Test-Path go)) { Start-Sleep -Milliseconds 200 }; echo last"
    };
    let (_, started) = gateway
        .call(
            &endpoint,
            "c1",
            &shell,
            json!({"command": command, "cwd": work.path().to_str().unwrap(), "run_in_background": true}),
        )
        .await;
    assert_ne!(started["result"]["isError"], true, "{started}");
    let id = page(&desk).await["activity"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let entry = || async {
        let path = format!("/machine-mcp/activity/{id}");
        call(&desk, "GET", &path, None).await.body
    };
    let prints = |entry: &Value, word: &str| entry["output"].as_str().unwrap().contains(word);
    let running = until("its first line shows", || async {
        let now = entry().await;
        prints(&now, "first").then_some(now)
    })
    .await;
    assert_eq!(running["status"], "running");
    assert!(!prints(&running, "last"), "{running}");

    std::fs::write(work.path().join("go"), "").unwrap();
    let ended = until("it ends", || async {
        let now = entry().await;
        (now["status"] == "done").then_some(now)
    })
    .await;
    assert!(prints(&ended, "first") && prints(&ended, "last"), "{ended}");
    assert!(!prints(&ended, "TaskOutput"), "not the call's own answer");
}

#[tokio::test]
async fn what_a_finished_command_left_running_is_listed_and_can_be_stopped() {
    let cloud = FakeCloud::start().await;
    let (desk, _, gateway, endpoint) = switched_on(&cloud).await;
    let shell = shell(&gateway.describe(&endpoint).await.1);
    if shell != "Bash" {
        return;
    }
    let (_, ran) = gateway
        .call(&endpoint, "c1", &shell, json!({"command": "sleep 300 &"}))
        .await;
    assert_ne!(ran["result"]["isError"], true, "{ran}");
    let now = page(&desk).await;
    assert_eq!(now["activity"][0]["status"], "done");
    assert_eq!(now["tasks"][0]["running"], true, "{now}");
    let id = now["tasks"][0]["id"].as_str().unwrap();
    let stop = format!("/machine-mcp/tasks/{id}/stop");
    let stopped = call(&desk, "POST", &stop, None).await;
    assert_eq!(stopped.status, 200, "{}", stopped.raw);
    idle(&desk).await;
    assert_eq!(call(&desk, "POST", &stop, None).await.status, 404);
}

#[tokio::test]
async fn the_page_tells_an_ended_sign_in_from_a_server_that_is_down() {
    let cloud = FakeCloud::start().await;
    cloud.set_short_tokens(true);
    let (desk, _, _gateway, endpoint) = switched_on(&cloud).await;
    cloud.add_mcp_client(&endpoint, "claude", "Claude");
    // A change here makes the page ask again, whether or not it works.
    assert_eq!(turn_on(&desk, false).await.status, 200);
    let well = page(&desk).await;
    assert!(well.get("agents_error").is_none(), "{well}");

    cloud.set_auth_down(true);
    let failed = turn_on(&desk, false).await;
    assert_eq!(
        (failed.status, &failed.body["code"]),
        (502, &json!("cloud_unreachable"))
    );
    let down = page(&desk).await;
    assert_eq!(down["agents_error"]["code"], "cloud_unreachable");
    assert_eq!(down["agents"][0]["name"], "Claude", "what was known stays");

    cloud.set_auth_down(false);
    cloud.end_sign_ins();
    let refused = turn_on(&desk, false).await;
    assert_eq!(
        (refused.status, &refused.body["code"]),
        (401, &json!("signed_out"))
    );
    let ended = page(&desk).await;
    assert_eq!(ended["agents_error"]["code"], "signed_out");
    assert!(ended["agents_error"]["message"].is_string());
    assert_eq!(ended["enabled"], true, "agents still get through");

    sign_in(&desk).await;
    until("the page has the list again", || async {
        let page = page(&desk).await;
        page.get("agents_error").is_none().then_some(())
    })
    .await;
    assert_eq!(page(&desk).await["enabled"], true);
}

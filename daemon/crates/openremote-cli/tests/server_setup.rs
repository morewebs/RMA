//! `rma-cli server` against a mocked daemon: it says nothing of itself until
//! the user lets chats add servers, and never calls half a setup done.

use std::sync::{Arc, Mutex};

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{Value, json};

use openremote_cli::commands::{parse_cli_args, render_command_help};
use openremote_cli::config::{ENV_RMA_API_URL, ENV_RMA_CHAT_ID, ENV_RMA_DATA_DIR};
use openremote_cli::config::{PORT_FILE, TOKEN_FILE};
use openremote_cli::{EnvLookup, run_cli};

const CHAT: &str = "1111aaaa-0000-0000-0000-000000000001";
const RUN: &str = "2222bbbb-0000-0000-0000-000000000002";

#[derive(Default)]
struct Daemon {
    on: bool,
    started: Mutex<Vec<Value>>,
    /// What a run is now; None is gone.
    run: Mutex<Option<Value>>,
}

type Answer = (StatusCode, Json<Value>);

fn missing() -> Answer {
    (StatusCode::NOT_FOUND, Json(json!({ "error": "not here" })))
}

struct Bench {
    dir: tempfile::TempDir,
    daemon: Arc<Daemon>,
}

impl Bench {
    async fn new(on: bool) -> Self {
        let daemon = Arc::new(Daemon {
            on,
            ..Daemon::default()
        });
        async fn available(State(it): State<Arc<Daemon>>, Path(chat): Path<String>) -> Answer {
            if it.on && chat == CHAT {
                return (StatusCode::OK, Json(json!({ "available": true })));
            }
            missing()
        }
        async fn start(State(it): State<Arc<Daemon>>, Json(body): Json<Value>) -> Answer {
            if body["host"] == "busy" {
                let said = json!({ "error": "that host is already being set up" });
                return (StatusCode::CONFLICT, Json(said));
            }
            it.started.lock().unwrap().push(body.clone());
            let run = json!({ "id": RUN, "host": body["host"], "state": "connecting" });
            (StatusCode::OK, Json(run))
        }
        async fn read(State(it): State<Arc<Daemon>>) -> Answer {
            match it.run.lock().unwrap().clone() {
                Some(run) => (StatusCode::OK, Json(run)),
                None => missing(),
            }
        }
        let router = Router::new()
            .route("/machine-setup/agent/{chat}/available", get(available))
            .route("/machine-setup/agent/{chat}/runs", post(start))
            .route("/machine-setup/agent/{chat}/runs/{id}", get(read))
            .with_state(Arc::clone(&daemon));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move { axum::serve(listener, router).await });
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(PORT_FILE), port.to_string()).unwrap();
        std::fs::write(dir.path().join(TOKEN_FILE), "secret").unwrap();
        Self { dir, daemon }
    }

    async fn says(&self, args: &[&str]) -> (u8, String, String) {
        let dir = self.dir.path().to_string_lossy().into_owned();
        // An address for other commands does not lead this one elsewhere.
        let env = EnvLookup::from_pairs([
            (ENV_RMA_CHAT_ID, CHAT),
            (ENV_RMA_DATA_DIR, dir.as_str()),
            (ENV_RMA_API_URL, "http://127.0.0.1:9"),
        ]);
        run(&env, args).await
    }

    fn is_now(&self, state: &str, problem: Option<&str>) {
        let mut run = json!({ "id": RUN, "host": "web", "state": state });
        if let Some(problem) = problem {
            run["problem"] = json!(problem);
        }
        *self.daemon.run.lock().unwrap() = Some(run);
    }

    fn started(&self) -> Vec<Value> {
        self.daemon.started.lock().unwrap().clone()
    }
}

async fn run(env: &EnvLookup, args: &[&str]) -> (u8, String, String) {
    let args: Vec<String> = args.iter().map(ToString::to_string).collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run_cli("rma-cli", &args, env, false, &mut out, &mut err).await;
    let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap();
    (code, text(out), text(err))
}

#[tokio::test]
async fn off_shows_nothing_and_starts_nothing() {
    let bench = Bench::new(false).await;
    for args in [
        &["server"][..],
        &["server", "--help"],
        &["server", "add", "--help"],
        &["server", "add", "web"],
        &["server", "status", RUN],
        &["server", "nonsense"],
    ] {
        let (code, out, err) = bench.says(args).await;
        assert_eq!(code, 3, "{args:?}: {err}");
        assert!(out.is_empty(), "{args:?}: {out}");
        assert!(err.contains("Settings > Context"), "{args:?}: {err}");
        assert!(!err.contains("ssh"), "{args:?}: {err}");
    }
    assert!(bench.started().is_empty());
}

#[tokio::test]
async fn without_a_chat_it_does_not_ask_the_daemon() {
    let (code, _, err) = run(&EnvLookup::from_pairs([]), &["server", "add", "--help"]).await;
    assert_eq!(code, 3);
    assert!(err.contains("in a chat"), "{err}");
}

#[tokio::test]
async fn help_is_there_once_it_is_on_and_starts_nothing() {
    let bench = Bench::new(true).await;
    let (code, out, _) = bench.says(&["server", "--help"]).await;
    assert_eq!(code, 0);
    for verb in ["add", "status"] {
        assert!(out.contains(verb), "{out}");
    }
    let (code, out, _) = bench.says(&["server", "add", "--help"]).await;
    assert_eq!(code, 0);
    for said in [
        "Example:",
        "a host the user named",
        "RMA Cloud",
        "server status",
    ] {
        assert!(out.contains(said), "{said}: {out}");
    }
    for bad in [
        &["server", "add"][..],
        &["server", "add", "web", "--force"],
        &["server", "status", "../../sessions"],
    ] {
        let (code, _, err) = bench.says(bad).await;
        assert_eq!(code, 2, "{bad:?}: {err}");
    }
    assert!(bench.started().is_empty());
}

#[tokio::test]
async fn a_setup_is_started_once_and_followed_to_its_end() {
    let bench = Bench::new(true).await;
    let add = [
        "server",
        "add",
        "me@web:22",
        "--app",
        "claude",
        "--app",
        "codex",
    ];
    let (code, out, err) = bench.says(&add).await;
    assert_eq!(code, 0, "{err}");
    let status = format!("rma-cli server status {RUN}");
    assert!(
        out.contains("state: connecting") && out.contains(&status),
        "{out}"
    );
    let wanted = json!({ "host": "me@web:22", "apps": ["claude", "codex"] });
    assert_eq!(bench.started(), [wanted]);

    let status = ["server", "status", RUN];
    for (state, problem, code, said) in [
        ("installing", None, 0, "five seconds"),
        ("confirm_host", None, 0, "Machines"),
        ("ready", None, 0, "Done"),
        ("failed", Some("key_changed"), 1, "Stop"),
        ("failed", Some("password"), 1, "SSH key"),
        ("failed", None, 1, "did not work"),
    ] {
        bench.is_now(state, problem);
        let (got, out, err) = bench.says(&status).await;
        assert_eq!(got, code, "{state}: {out}{err}");
        assert!(out.contains(said), "{state}: {out}");
        assert_eq!(out.contains("Done"), state == "ready", "{out}");
    }

    // Gone is not done.
    *bench.daemon.run.lock().unwrap() = None;
    let (code, out, err) = bench.says(&status).await;
    assert_eq!((code, out.as_str()), (1, ""));
    assert!(err.contains("gone"), "{err}");

    let (code, _, err) = bench.says(&["server", "add", "busy"]).await;
    assert_eq!(code, 5);
    assert!(err.contains("already being set up"), "{err}");
}

/// What `rma_cli_help` and `rma_cli_exec` read, and the root's help.
#[tokio::test]
async fn nothing_else_tells_of_it() {
    let path = |names: &[&str]| -> Vec<String> { names.iter().map(ToString::to_string).collect() };
    let root = render_command_help(&[]).unwrap();
    assert!(
        !root
            .lines()
            .any(|line| line.trim_start().starts_with("server "))
    );
    assert!(!root.contains("over SSH"), "{root}");
    assert!(render_command_help(&path(&["server"])).is_err());
    let refused = parse_cli_args("rma-mcp", &path(&["server", "add", "web"]));
    let refused = refused.err().expect("no such command").to_string();
    assert!(!refused.contains("server add <"), "{refused}");
    let (code, out, _) = run(&EnvLookup::from_pairs([]), &["--help"]).await;
    assert_eq!(code, 0);
    assert!(!out.contains("server add"), "{out}");
}

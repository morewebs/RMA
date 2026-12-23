//! An engine with its own folders, and short ways to call it.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use openremote_machine::{
    Access, Call, CallEnd, CallStart, Computer, Engine, EngineOptions, Observer,
};
use serde_json::{Value, json};

/// Remembers every event as a short line, and the ends in full.
#[derive(Default)]
pub struct Recorder {
    pub events: Mutex<Vec<String>>,
    pub ends: Mutex<Vec<CallEnd>>,
}

impl Observer for Recorder {
    fn started(&self, start: &CallStart) {
        let line = format!(
            "started {} {}: {}",
            start.agent_name, start.tool, start.summary
        );
        self.events.lock().unwrap().push(line);
    }

    fn ended(&self, end: &CallEnd) {
        let state = match (end.stopped, end.failed, &end.task_id) {
            (true, ..) => "stopped",
            (_, true, _) => "failed",
            (_, _, Some(_)) => "task",
            _ => "done",
        };
        self.events.lock().unwrap().push(format!("ended {state}"));
        self.ends.lock().unwrap().push(end.clone());
    }

    fn task_ended(&self, _: &str, exit_code: Option<i32>, stopped: bool) {
        let line = format!("task ended {exit_code:?} stopped={stopped}");
        self.events.lock().unwrap().push(line);
    }

    fn tasks_changed(&self) {
        self.events.lock().unwrap().push("tasks changed".into());
    }
}

impl Recorder {
    pub fn lines(&self) -> Vec<String> {
        self.events.lock().unwrap().clone()
    }

    /// Waits for an event that begins with `start`.
    pub async fn wait_for(&self, start: &str) {
        until(start, || {
            self.lines().iter().any(|line| line.starts_with(start))
        })
        .await;
    }
}

pub struct Setup {
    pub engine: Engine,
    pub computer: Computer,
    pub seen: Arc<Recorder>,
    pub dir: tempfile::TempDir,
    calls: AtomicUsize,
}

/// An engine whose calls wait `limit` for a command.
pub fn setup(limit: Duration) -> Setup {
    let dir = tempfile::tempdir().unwrap();
    let start_in = dir.path().join("start here");
    std::fs::create_dir(&start_in).unwrap();
    let seen = Arc::new(Recorder::default());
    let engine = Engine::new(EngineOptions {
        dir: dir.path().join("engine"),
        private_dirs: Vec::new(),
        observer: seen.clone(),
    })
    .with_foreground_limit(limit);
    Setup {
        engine,
        computer: Computer {
            name: "Desk".into(),
            start_in,
            projects: Vec::new(),
        },
        seen,
        dir,
        calls: AtomicUsize::new(0),
    }
}

pub fn patient() -> Setup {
    setup(Duration::from_secs(45))
}

impl Setup {
    pub fn request(&self, agent: &str, tool: &str, arguments: Value) -> Call {
        Call {
            call_id: format!("call-{}", self.calls.fetch_add(1, Ordering::Relaxed)),
            agent_id: agent.into(),
            client_id: agent.into(),
            agent_name: agent.into(),
            tool: tool.into(),
            arguments,
            admission: None,
        }
    }

    pub async fn call(&self, tool: &str, arguments: Value) -> Value {
        let call = self.request("a", tool, arguments);
        self.engine.call(&self.computer, Access::Full, call).await
    }

    /// A call from another app.
    pub async fn call_as(&self, agent: &str, tool: &str, arguments: Value) -> Value {
        let call = self.request(agent, tool, arguments);
        self.engine.call(&self.computer, Access::Full, call).await
    }

    pub async fn bash(&self, command: &str) -> Value {
        self.call("Bash", json!({ "command": command })).await
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.computer.start_in.join(name)
    }
}

pub fn text(result: &Value) -> &str {
    result["content"][0]["text"].as_str().unwrap()
}

pub fn failed(result: &Value) -> bool {
    result["isError"] == json!(true)
}

/// The id in a result that handed a command over.
pub fn task_id(result: &Value) -> String {
    let text = text(result);
    let (_, rest) = text
        .split_once("task_id \"")
        .unwrap_or_else(|| panic!("no task id in: {text}"));
    rest.split('"').next().unwrap().to_owned()
}

/// The log file a result names.
pub fn log(result: &Value) -> PathBuf {
    let text = text(result);
    let (_, rest) = text
        .split_once("Full output: ")
        .unwrap_or_else(|| panic!("no log in: {text}"));
    let name = rest.lines().next().unwrap();
    name.trim_end_matches(']').into()
}

pub async fn until(what: &str, mut ready: impl FnMut() -> bool) {
    for _ in 0..400 {
        if ready() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("waited too long for: {what}");
}

/// A command for a loop that writes to `name` for as long as it lives.
pub fn beat(name: &str) -> String {
    format!("while true; do echo x >> {name}; sleep 0.1; done")
}

pub async fn beating(path: &Path) {
    until("a heartbeat", || size(path) > 4).await;
}

/// Whether the loop that writes to `path` has ended.
pub async fn still(path: &Path) -> bool {
    let before = size(path);
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    size(path) == before
}

fn size(path: &Path) -> u64 {
    std::fs::metadata(path).map_or(0, |meta| meta.len())
}

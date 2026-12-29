//! A title from a thread of its own beside the chat's: Codex has no request
//! that writes one. The thread is never saved, has no tools and asks nobody.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use openremote_harness::titles::{TitleAnswer, request};
use openremote_harness::{DriverError, SpawnOptions};
use serde_json::{Value, json};
use tokio::sync::oneshot;

use crate::driver::{Shared, call_shared, write_frame};

const TURN_TIMEOUT: Duration = Duration::from_secs(45);
const CALL_TIMEOUT: Duration = Duration::from_secs(15);

/// The threads that write a title now, and what each has said.
#[derive(Default)]
pub(crate) struct TitleThreads(Mutex<HashMap<String, Turn>>);

struct Turn {
    said: String,
    done: Option<oneshot::Sender<Result<String, String>>>,
}

impl TitleThreads {
    fn threads(&self) -> std::sync::MutexGuard<'_, HashMap<String, Turn>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn begin(&self, thread: &str) -> oneshot::Receiver<Result<String, String>> {
        let (tx, rx) = oneshot::channel();
        let turn = Turn {
            said: String::new(),
            done: Some(tx),
        };
        self.threads().insert(thread.to_string(), turn);
        rx
    }

    /// Whether a frame is about one of these threads and not the chat.
    pub(crate) fn has(&self, params: &Value) -> bool {
        params
            .get("threadId")
            .and_then(Value::as_str)
            .is_some_and(|thread| self.threads().contains_key(thread))
    }

    /// Take a notification of one of these threads. False for the chat's own.
    pub(crate) fn read(&self, method: &str, params: &Value) -> bool {
        let mut threads = self.threads();
        let turn = params
            .get("threadId")
            .and_then(Value::as_str)
            .and_then(|thread| threads.get_mut(thread));
        let Some(turn) = turn else {
            return false;
        };
        match method {
            "item/completed" if params.pointer("/item/type") == Some(&json!("agentMessage")) => {
                if let Some(text) = params.pointer("/item/text").and_then(Value::as_str) {
                    turn.said = text.to_string();
                }
            }
            "turn/completed" => {
                let completed = params.pointer("/turn/status") == Some(&json!("completed"));
                let outcome = if completed {
                    Ok(std::mem::take(&mut turn.said))
                } else {
                    let why = params
                        .pointer("/turn/error/message")
                        .and_then(Value::as_str);
                    Err(why.unwrap_or("Codex did not say why").to_string())
                };
                if let Some(done) = turn.done.take() {
                    let _ = done.send(outcome);
                }
            }
            _ => {}
        }
        true
    }

    fn end(&self, thread: &str) {
        self.threads().remove(thread);
    }
}

/// How a title's thread starts: on the chat's own model and provider, with
/// everything off that a title does not need.
pub(crate) fn thread_params(opts: &SpawnOptions) -> Value {
    let on_plan = opts.codex_plan_token.is_some();
    let mut params = json!({
        "cwd": if on_plan { opts.account_home() } else { Some(opts.cwd.as_path()) },
        "approvalPolicy": "never",
        "sandbox": "read-only",
        "ephemeral": true,
        "baseInstructions": "You name conversations. Answer with a title only.",
        "config": {
            "features.apps": false,
            "features.plugins": false,
            "features.shell_tool": false,
            "features.multi_agent": false,
            "features.skills": false,
            "web_search": "disabled",
            "project_doc_max_bytes": 0,
            "include_environment_context": false,
            "include_permissions_instructions": false,
            "include_apps_instructions": false,
            "skills.include_instructions": false,
        },
    });
    if on_plan {
        params["modelProvider"] = json!(crate::chatgpt_plan::PROVIDER);
    } else if opts.endpoint.is_some() {
        params["modelProvider"] = json!(openremote_harness::connection::PROVIDER);
    } else {
        // A server of the user's own may refuse the word.
        params["config"]["model_reasoning_effort"] = json!("low");
    }
    if let Some(model) = &opts.model {
        params["model"] = json!(model);
    }
    params
}

/// Write a title in the background. `ids` are for the calls it makes.
pub(crate) fn write(shared: Arc<Shared>, params: Value, about: &str, ids: [u64; 3]) -> TitleAnswer {
    let (tx, rx) = oneshot::channel();
    let text = request(about);
    tokio::spawn(async move {
        let title = written(&shared, params, &text, ids).await;
        let _ = tx.send(title.map_err(|error| match error {
            DriverError::Harness(why) => why,
            other => other.to_string(),
        }));
    });
    rx
}

async fn written(
    shared: &Shared,
    params: Value,
    text: &str,
    [start, turn, end]: [u64; 3],
) -> Result<String, DriverError> {
    let started = call_shared(shared, start, "thread/start", params, CALL_TIMEOUT).await?;
    let thread = started
        .pointer("/thread/id")
        .and_then(Value::as_str)
        .ok_or_else(|| DriverError::Protocol("codex started no thread for a title".into()))?;
    let done = shared.titles.begin(thread);
    let asked = json!({
        "threadId": thread,
        "input": [{"type": "text", "text": text, "text_elements": []}],
    });
    let title = match call_shared(shared, turn, "turn/start", asked, CALL_TIMEOUT).await {
        Err(error) => Err(error),
        Ok(_) => match tokio::time::timeout(TURN_TIMEOUT, done).await {
            Ok(Ok(outcome)) => outcome.map_err(DriverError::Harness),
            Ok(Err(_)) => Err(DriverError::Gone),
            Err(_) => Err(DriverError::Harness("Codex took too long".into())),
        },
    };
    // Its last words may still be on the way: they are nobody's until Codex
    // has let the thread go.
    let gone = json!({"threadId": thread});
    let _ = call_shared(shared, end, "thread/unsubscribe", gone, CALL_TIMEOUT).await;
    shared.titles.end(thread);
    title
}

/// Codex shows the title too. What it answers is of no use to the chat.
pub(crate) async fn keep(shared: &Shared, id: u64, thread: &str, title: &str) {
    let named = json!({
        "id": id,
        "method": "thread/name/set",
        "params": {"threadId": thread, "name": title},
    });
    let _ = write_frame(shared, &named).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_title_threads_words_are_its_own() {
        let titles = TitleThreads::default();
        let done = titles.begin("t-title");
        let said = |thread: &str, text: &str| {
            let item = json!({"type": "agentMessage", "text": text});
            json!({"threadId": thread, "item": item})
        };
        assert!(!titles.read("item/completed", &said("main", "Hello")));
        assert!(titles.read("item/completed", &said("t-title", "Fix login")));
        assert!(titles.has(&json!({"threadId": "t-title"})));
        assert!(!titles.has(&json!({"threadId": "main"})));
        let end = json!({"threadId": "t-title", "turn": {"id": "t1", "status": "completed"}});
        assert!(titles.read("turn/completed", &end));
        assert_eq!(done.await.unwrap(), Ok("Fix login".to_string()));
        titles.end("t-title");
        assert!(!titles.read("turn/completed", &end));
    }

    #[tokio::test]
    async fn a_failed_title_says_why() {
        let titles = TitleThreads::default();
        let done = titles.begin("t-title");
        titles.read(
            "turn/completed",
            &json!({"threadId": "t-title", "turn": {"status": "failed",
                "error": {"message": "You've hit your usage limit."}}}),
        );
        assert_eq!(
            done.await.unwrap(),
            Err("You've hit your usage limit.".to_string())
        );
    }

    #[test]
    fn a_title_runs_on_the_chats_model_without_saving_or_asking() {
        let opts = SpawnOptions {
            model: Some("gpt-5.5".into()),
            ..Default::default()
        };
        let params = thread_params(&opts);
        assert_eq!(params["ephemeral"], true);
        assert_eq!(params["approvalPolicy"], "never");
        assert_eq!(params["sandbox"], "read-only");
        assert_eq!(params["model"], "gpt-5.5");
        assert!(params.get("modelProvider").is_none());
    }
}

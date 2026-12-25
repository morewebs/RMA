//! OpenCode's model catalog: a short-lived `opencode serve`, then
//! `GET /api/model`. v2 wraps the list as `{data: Model.Info[]}`.
//! Each pick word is `providerID/id`, the shape the session body takes.

use std::process::Stdio;
use std::time::Duration;

use openremote_harness::{AccountLaunch, DriverError, ModelDescriptor, Resolution};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use uuid::Uuid;

use crate::listen::parse_listen_line;

pub async fn models(resolution: &Resolution) -> Result<Vec<ModelDescriptor>, DriverError> {
    models_on(resolution, None).await
}

/// The same list as an added account has it, when one is given.
pub async fn models_on(
    resolution: &Resolution,
    account: Option<&AccountLaunch>,
) -> Result<Vec<ModelDescriptor>, DriverError> {
    let mut command = match resolution {
        Resolution::Executable(path) => Command::new(path),
        Resolution::NodeScript { node, script } => {
            let mut c = Command::new(node);
            c.arg(script);
            c
        }
        Resolution::Unavailable => {
            return Err(DriverError::Spawn("opencode CLI not found".to_string()));
        }
    };
    let password = Uuid::new_v4().to_string();
    command
        .args(account.iter().flat_map(|account| &account.args))
        .args(["serve", "--port", "0", "--hostname", "127.0.0.1"])
        .env("OPENCODE_SERVER_PASSWORD", &password)
        .current_dir(std::env::temp_dir())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if let Some(account) = account {
        command.env(
            "OPENCODE_CONFIG_CONTENT",
            format!("{{{}}}", crate::account::CONFIG),
        );
        account.apply(&mut command);
    }
    #[cfg(windows)]
    command.creation_flags(openremote_harness::creation_flags());
    let mut child = command
        .spawn()
        .map_err(|e| DriverError::Spawn(format!("opencode models: {e}")))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| DriverError::Spawn("stdout not piped".into()))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| DriverError::Spawn("stderr not piped".into()))?;
    let ask = async {
        let mut lines = BufReader::new(stdout).lines();
        let port = loop {
            let Some(line) = lines.next_line().await? else {
                let detail = crate::driver::stderr_excerpt(stderr).await;
                return Err(if detail.is_empty() {
                    DriverError::Protocol("opencode exited before listening".into())
                } else {
                    DriverError::Protocol(format!("opencode exited before listening: {detail}"))
                });
            };
            if let Some((_, port)) = parse_listen_line(&line) {
                break port;
            }
        };
        listed(port, &password).await
    };
    let answer = tokio::time::timeout(Duration::from_secs(30), ask).await;
    let _ = child.start_kill();
    match answer {
        Ok(result) => result,
        Err(_) => Err(DriverError::Protocol(
            "opencode did not list models in time".into(),
        )),
    }
}

/// What the server on `port`, which has only just started, lists once its
/// catalog has loaded.
pub(crate) async fn listed(port: u16, password: &str) -> Result<Vec<ModelDescriptor>, DriverError> {
    // The event stream says when the catalog has loaded (after_load).
    let (tx, mut signals) = tokio::sync::mpsc::unbounded_channel();
    let watcher = crate::http::HttpClient::new(port, password);
    let watch = tokio::spawn(async move {
        let on_event = |event: Value| {
            let signal = match event.get("type").and_then(Value::as_str) {
                Some("server.connected") => Some(Loading::Subscribed),
                Some("model.updated") => Some(Loading::ModelsLoaded),
                _ => None,
            };
            let open = signal.is_none_or(|signal| tx.send(signal).is_ok());
            std::future::ready(open)
        };
        // v2 is `/api/event`; v1 served the bus at `/event`. A path that
        // is not a stream fails at once, and the next one is tried.
        if watcher.sse("/api/event", on_event).await.is_err() {
            let _ = watcher.sse("/event", on_event).await;
        }
        // The stream has ended either way: dropping the sender tells the
        // probe so, and it stops waiting for word of the load.
    });
    let client = crate::http::HttpClient::new(port, password);
    let listed = after_load(
        || async {
            // v2 is `/api/model`. v1 served the same list at `/model`.
            match client.get("/api/model").await {
                Ok(value) => Ok(value),
                Err(_) => client.get("/model").await,
            }
        },
        &mut signals,
        LOAD_WAITS,
    )
    .await;
    watch.abort();
    listed
}

/// The pauses before asking a fresh server again while its list is empty:
/// about 6 s in all, well inside the probe's 30 s cap. The list has been
/// seen to land within a second of the first empty answer.
pub(crate) const SETTLE_WAITS: [Duration; 7] = [
    Duration::from_millis(100),
    Duration::from_millis(200),
    Duration::from_millis(400),
    Duration::from_millis(800),
    Duration::from_millis(1500),
    Duration::from_millis(1500),
    Duration::from_millis(1500),
];

/// The catalog from a freshly started server that gives no word of when it
/// has loaded, from its first answer. OpenCode 2.4 starts listening, and
/// answers `/api/model`, before its providers have loaded: the first answer
/// can be an empty list that is the whole catalog a moment later. Read once,
/// that `[]` reaches the console as "this App lists no models" and the model
/// picker disappears. So an empty list is asked again after each wait, and
/// is the answer only once they run out. A failed ask is returned at once:
/// it is the probe failing, not a list.
async fn settled<F, Fut>(
    first: &Value,
    mut fetch: F,
    waits: &[Duration],
) -> Result<Vec<ModelDescriptor>, DriverError>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<Value, DriverError>>,
{
    let mut rows = descriptors(first);
    for wait in waits {
        if !rows.is_empty() {
            break;
        }
        tokio::time::sleep(*wait).await;
        rows = descriptors(&fetch().await?);
    }
    Ok(rows)
}

/// What the server's event stream says while the probe waits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Loading {
    /// `server.connected`: the subscription is live.
    Subscribed,
    /// `model.updated`: the model catalog has (re)loaded.
    ModelsLoaded,
}

/// How long each stage of [`after_load`] may wait.
pub(crate) struct LoadWaits<'a> {
    pub subscribe: Duration,
    pub load: Duration,
    pub settle: &'a [Duration],
}

/// The probe's waits: the subscription is live within milliseconds; the
/// catalog has loaded within about a second, but OpenCode's own free models
/// come over the network, so a slow link is given time.
pub(crate) const LOAD_WAITS: LoadWaits<'static> = LoadWaits {
    subscribe: Duration::from_secs(3),
    load: Duration::from_secs(12),
    settle: &SETTLE_WAITS,
};

/// The catalog once the server says it has loaded. OpenCode 2.4 loads its
/// providers in stages after it starts listening: `/api/model` answers `[]`
/// first, then the providers the user connected (their key is local), and
/// only then OpenCode's own free models, fetched from opencode.ai. An answer
/// read too early is short, not wrong-looking, so no rule on the list itself
/// can tell it is unfinished. The server says when it is: one `model.updated`
/// on its event stream once the catalog has loaded. So the probe subscribes
/// first (so the event cannot pass before it listens), asks (which also
/// starts the load), and asks again on that event.
///
/// A server without the event stream (OpenCode 1.x), or one whose event does
/// not come in time, falls back to [`settled`]: its first answer, asked again
/// only while it is empty.
pub(crate) async fn after_load<F, Fut>(
    mut fetch: F,
    signals: &mut tokio::sync::mpsc::UnboundedReceiver<Loading>,
    waits: LoadWaits<'_>,
) -> Result<Vec<ModelDescriptor>, DriverError>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<Value, DriverError>>,
{
    let subscribed = wait_for(signals, Loading::Subscribed, waits.subscribe).await;
    let first = fetch().await?;
    if subscribed && wait_for(signals, Loading::ModelsLoaded, waits.load).await {
        return Ok(descriptors(&fetch().await?));
    }
    settled(&first, fetch, waits.settle).await
}

/// Whether `want` arrives within `limit`. Other signals are passed over; a
/// stream that has ended answers `false` at once.
async fn wait_for(
    signals: &mut tokio::sync::mpsc::UnboundedReceiver<Loading>,
    want: Loading,
    limit: Duration,
) -> bool {
    let wait = async {
        while let Some(signal) = signals.recv().await {
            if signal == want {
                return true;
            }
        }
        false
    };
    tokio::time::timeout(limit, wait).await.unwrap_or(false)
}

/// `providerID/id` is the pick word. The session reports `id` back, so
/// that spelling is `resolved_model` and the chip still finds the row.
pub(crate) fn descriptors(value: &Value) -> Vec<ModelDescriptor> {
    let rows = value
        .get("data")
        .and_then(Value::as_array)
        .or_else(|| value.as_array());
    let Some(rows) = rows else {
        return Vec::new();
    };
    rows.iter()
        .filter(|row| row.get("enabled").and_then(Value::as_bool) != Some(false))
        .filter_map(|row| {
            let id = row.get("id").and_then(Value::as_str)?.trim();
            if id.is_empty() {
                return None;
            }
            let provider = row
                .get("providerID")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty());
            let model = match provider {
                Some(provider) => crate::model_key(provider, id),
                // Older rows without a separate provider can already contain
                // a qualified model. Preserve their existing pick word.
                None if id.contains('/') => id.to_string(),
                None => crate::model_key("opencode", id),
            };
            let reasoning_efforts = row
                .get("variants")
                .and_then(Value::as_array)
                .map(|variants| {
                    variants
                        .iter()
                        .filter_map(|variant| {
                            variant
                                .get("id")
                                .and_then(Value::as_str)
                                .filter(|s| !s.is_empty())
                                .map(str::to_string)
                        })
                        .collect()
                })
                .unwrap_or_default();
            Some(ModelDescriptor {
                model,
                display_name: row
                    .get("name")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string),
                resolved_model: Some(id.to_string()),
                reasoning_efforts,
                is_default: false,
                // OpenCode's catalog has no second line or notice to show.
                detail: None,
                note: None,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn v2_catalog_uses_provider_and_id() {
        let listed = json!({
            "data": [
                {"id": "flint-40b-free", "providerID": "opencode", "name": "Flint 40B Free", "enabled": true},
                {"id": "hidden", "providerID": "opencode", "name": "Hidden", "enabled": false}
            ]
        });
        let rows = descriptors(&listed);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].model, "opencode/flint-40b-free");
        assert_eq!(rows[0].resolved_model.as_deref(), Some("flint-40b-free"));
        assert_eq!(rows[0].display_name.as_deref(), Some("Flint 40B Free"));
    }

    /// A fetch that answers each listed value in turn and counts its calls.
    fn answers(
        values: Vec<Value>,
    ) -> (
        std::sync::Arc<std::sync::atomic::AtomicUsize>,
        impl FnMut() -> std::future::Ready<Result<Value, DriverError>>,
    ) {
        let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seen = std::sync::Arc::clone(&calls);
        let fetch = move || {
            let i = seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            std::future::ready(Ok(values[i.min(values.len() - 1)].clone()))
        };
        (calls, fetch)
    }

    /// `after_load` against a server with no event stream (its stream ends
    /// at once): the empty-list retry is all that runs.
    async fn without_stream<F, Fut>(
        fetch: F,
        settle: &[Duration],
    ) -> Result<Vec<ModelDescriptor>, DriverError>
    where
        F: FnMut() -> Fut,
        Fut: std::future::Future<Output = Result<Value, DriverError>>,
    {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        drop(tx);
        let waits = LoadWaits {
            subscribe: Duration::from_secs(5),
            load: Duration::from_secs(5),
            settle,
        };
        after_load(fetch, &mut rx, waits).await
    }

    #[tokio::test]
    async fn an_empty_list_from_a_fresh_server_is_asked_again() {
        // OpenCode 2.4 answers `/api/model` before its providers have
        // loaded: `[]` first, the whole list a moment later.
        let empty = json!({"data": []});
        let full = json!({"data": [{"id": "flint-40b-free", "providerID": "opencode"}]});
        let (calls, fetch) = answers(vec![empty.clone(), empty, full]);
        let waits = [Duration::ZERO; 4];
        let rows = without_stream(fetch, &waits).await.unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].model, "opencode/flint-40b-free");
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn a_list_that_stays_empty_is_the_answer_once_the_waits_run_out() {
        let (calls, fetch) = answers(vec![json!({"data": []})]);
        let waits = [Duration::ZERO; 3];
        let rows = without_stream(fetch, &waits).await.unwrap();
        assert!(rows.is_empty());
        // The first ask, then one more per wait.
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 4);
    }

    #[tokio::test]
    async fn a_full_first_answer_is_not_asked_again() {
        let full = json!({"data": [{"id": "flint-40b-free", "providerID": "opencode"}]});
        let (calls, fetch) = answers(vec![full]);
        let rows = without_stream(fetch, &[Duration::ZERO; 3]).await.unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    fn partial() -> Value {
        // What 2.4 lists between its stages: a connected provider is in,
        // OpenCode's own free catalog is not yet.
        json!({"data": [{"id": "gpt-6.1", "providerID": "openai"}]})
    }

    fn whole() -> Value {
        json!({"data": [
            {"id": "gpt-6.1", "providerID": "openai"},
            {"id": "flint-40b-free", "providerID": "opencode"}
        ]})
    }

    fn signals(
        queued: &[Loading],
    ) -> (
        tokio::sync::mpsc::UnboundedSender<Loading>,
        tokio::sync::mpsc::UnboundedReceiver<Loading>,
    ) {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        for signal in queued {
            tx.send(*signal).unwrap();
        }
        (tx, rx)
    }

    const QUICK: LoadWaits<'static> = LoadWaits {
        subscribe: Duration::from_millis(50),
        load: Duration::from_millis(50),
        settle: &[Duration::ZERO; 3],
    };

    fn models_of(rows: &[ModelDescriptor]) -> Vec<&str> {
        rows.iter().map(|row| row.model.as_str()).collect()
    }

    #[tokio::test]
    async fn a_list_still_filling_in_is_read_again_once_the_models_have_loaded() {
        // The first stage is not empty, so retrying only on `[]` stops at
        // it and the free models never show.
        let (calls, fetch) = answers(vec![partial(), whole()]);
        let (_tx, mut rx) = signals(&[Loading::Subscribed, Loading::ModelsLoaded]);
        let rows = after_load(fetch, &mut rx, QUICK).await.unwrap();
        assert_eq!(
            models_of(&rows),
            ["openai/gpt-6.1", "opencode/flint-40b-free"]
        );
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn an_empty_first_answer_waits_for_the_load_as_well() {
        let (calls, fetch) = answers(vec![json!({"data": []}), whole()]);
        let (_tx, mut rx) = signals(&[Loading::Subscribed, Loading::ModelsLoaded]);
        let rows = after_load(fetch, &mut rx, QUICK).await.unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn without_an_event_stream_an_empty_list_is_still_asked_again() {
        // An older server with no `/api/event`: the stream ends at once.
        let (calls, fetch) = answers(vec![json!({"data": []}), json!({"data": []}), whole()]);
        let (tx, mut rx) = signals(&[]);
        drop(tx);
        let started = std::time::Instant::now();
        let rows = after_load(
            fetch,
            &mut rx,
            LoadWaits {
                subscribe: Duration::from_secs(5),
                load: Duration::from_secs(5),
                settle: &[Duration::ZERO; 3],
            },
        )
        .await
        .unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 3);
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "a closed stream is not waited on"
        );
    }

    #[tokio::test]
    async fn a_load_event_that_never_comes_is_waited_on_only_so_long() {
        let (calls, fetch) = answers(vec![partial()]);
        let (_tx, mut rx) = signals(&[Loading::Subscribed]);
        let rows = after_load(fetch, &mut rx, QUICK).await.unwrap();
        assert_eq!(models_of(&rows), ["openai/gpt-6.1"]);
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn a_failed_ask_while_waiting_for_the_load_is_the_probe_failing() {
        let fetch = || std::future::ready(Err(DriverError::Protocol("refused".into())));
        let (_tx, mut rx) = signals(&[Loading::Subscribed, Loading::ModelsLoaded]);
        assert!(after_load(fetch, &mut rx, QUICK).await.is_err());
    }

    #[tokio::test]
    async fn a_failed_ask_is_the_probe_failing_not_an_empty_list() {
        let fetch = || std::future::ready(Err(DriverError::Protocol("refused".into())));
        assert!(without_stream(fetch, &[Duration::ZERO; 3]).await.is_err());
    }

    #[test]
    fn v2_catalog_preserves_gateway_and_namespaced_model_id() {
        let rows = descriptors(&json!({"data": [
            {"id": "vendor/vision", "providerID": "fixture"},
            {"id": "fixture/vision", "providerID": "fixture"},
            {"id": "legacy/already-qualified"}
        ]}));
        assert_eq!(rows[0].model, "fixture/vendor/vision");
        assert_eq!(rows[0].resolved_model.as_deref(), Some("vendor/vision"));
        assert_eq!(rows[1].model, "fixture/fixture/vision");
        assert_eq!(rows[2].model, "legacy/already-qualified");
    }
}

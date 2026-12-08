//! OpenCode's model catalog: a short-lived `opencode serve`, then
//! `GET /api/model`. v2 wraps the list as `{data: Model.Info[]}`.
//! Each pick word is `providerID/id`, the shape the session body takes.

use std::process::Stdio;
use std::time::Duration;

use openremote_harness::{DriverError, ModelDescriptor, Resolution};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use uuid::Uuid;

use crate::listen::parse_listen_line;

pub async fn models(resolution: &Resolution) -> Result<Vec<ModelDescriptor>, DriverError> {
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
        .args(["serve", "--port", "0", "--hostname", "127.0.0.1"])
        .env("OPENCODE_SERVER_PASSWORD", &password)
        .current_dir(std::env::temp_dir())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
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
        let client = crate::http::HttpClient::new(port, &password);
        settled(
            || async {
                // v2 is `/api/model`. v1 served the same list at `/model`.
                match client.get("/api/model").await {
                    Ok(value) => Ok(value),
                    Err(_) => client.get("/model").await,
                }
            },
            &SETTLE_WAITS,
        )
        .await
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

/// The catalog from a freshly started server. OpenCode 2.4 starts
/// listening, and answers `/api/model`, before its providers have loaded:
/// the first answer can be an empty list that is the whole catalog a
/// moment later. Read once, that `[]` reaches the console as "this App
/// lists no models" and the model picker disappears. So an empty list is
/// asked again after each wait, and is the answer only once they run out.
/// A failed ask is returned at once: it is the probe failing, not a list.
pub(crate) async fn settled<F, Fut>(
    mut fetch: F,
    waits: &[Duration],
) -> Result<Vec<ModelDescriptor>, DriverError>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<Value, DriverError>>,
{
    let mut rows = descriptors(&fetch().await?);
    for wait in waits {
        if !rows.is_empty() {
            break;
        }
        tokio::time::sleep(*wait).await;
        rows = descriptors(&fetch().await?);
    }
    Ok(rows)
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

    #[tokio::test]
    async fn an_empty_list_from_a_fresh_server_is_asked_again() {
        // OpenCode 2.4 answers `/api/model` before its providers have
        // loaded: `[]` first, the whole list a moment later.
        let empty = json!({"data": []});
        let full = json!({"data": [{"id": "flint-40b-free", "providerID": "opencode"}]});
        let (calls, fetch) = answers(vec![empty.clone(), empty, full]);
        let waits = [Duration::ZERO; 4];
        let rows = settled(fetch, &waits).await.unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].model, "opencode/flint-40b-free");
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn a_list_that_stays_empty_is_the_answer_once_the_waits_run_out() {
        let (calls, fetch) = answers(vec![json!({"data": []})]);
        let waits = [Duration::ZERO; 3];
        let rows = settled(fetch, &waits).await.unwrap();
        assert!(rows.is_empty());
        // The first ask, then one more per wait.
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 4);
    }

    #[tokio::test]
    async fn a_full_first_answer_is_not_asked_again() {
        let full = json!({"data": [{"id": "flint-40b-free", "providerID": "opencode"}]});
        let (calls, fetch) = answers(vec![full]);
        let rows = settled(fetch, &[Duration::ZERO; 3]).await.unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn a_failed_ask_is_the_probe_failing_not_an_empty_list() {
        let fetch = || std::future::ready(Err(DriverError::Protocol("refused".into())));
        assert!(settled(fetch, &[Duration::ZERO; 3]).await.is_err());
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

//! Provider limits are account-wide, independent of chat context statistics.
use super::{Resolution, Supervisor, backend_resolution};
use futures_util::{StreamExt, stream};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    path::PathBuf,
    process::Stdio,
    time::{Duration, Instant},
};

#[derive(Clone, Serialize)]
struct Window {
    label: String,
    left: u8,
    reset: Option<i64>,
}

#[derive(Clone, Default, Serialize)]
struct Limits {
    plan: Option<String>,
    credits: Option<f64>,
    windows: Vec<Window>,
    #[serde(skip_serializing_if = "Option::is_none")]
    status: Option<&'static str>,
}

pub(super) struct ClaudeUsage {
    credential: u64,
    retry_at: Instant,
    limits: Limits,
}

fn reset_time(value: &Value) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(value.as_str()?)
        .ok()
        .map(|t| t.timestamp_millis())
}

impl Limits {
    fn rate_limited(&mut self, retry_after: Option<&str>) -> Duration {
        self.status = Some("rate_limited");
        retry_after
            .and_then(|value| {
                if let Ok(seconds) = value.parse::<u64>() {
                    return Some(Duration::from_secs(seconds));
                }
                (chrono::DateTime::parse_from_rfc2822(value).ok()?.to_utc() - chrono::Utc::now())
                    .to_std()
                    .ok()
            })
            .unwrap_or(Duration::from_secs(300))
            .clamp(Duration::from_secs(45), Duration::from_secs(86400))
    }

    fn add(&mut self, label: &str, used: &Value, reset: Option<i64>) {
        if let Some(pct) = used.as_f64().filter(|n| *n >= 0.0) {
            self.windows.push(Window {
                label: label.into(),
                left: (100.0 - pct).max(0.0).round() as u8,
                reset,
            });
        }
    }
}

fn plan(value: &Value) -> Option<String> {
    value
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= 64)
        .map(|s| s.replace('_', " "))
}

fn parse(app: &str, body: &Value) -> Limits {
    let mut result = Limits::default();
    match app {
        "codex" => {
            result.plan = plan(&body["plan_type"]);
            let balance = &body["credits"]["balance"];
            result.credits = balance
                .as_f64()
                .or_else(|| balance.as_str()?.parse().ok())
                .filter(|v| v.is_finite());
            for (name, fallback) in [
                ("primary_window", "Primary"),
                ("secondary_window", "Secondary"),
            ] {
                let w = &body["rate_limit"][name];
                let label = match w["limit_window_seconds"].as_i64() {
                    Some(604800) => "Weekly".into(),
                    Some(86400) => "Daily".into(),
                    Some(s) if s > 0 && s % 3600 == 0 => format!("{}-hour limit", s / 3600),
                    _ => fallback.into(),
                };
                result.add(
                    &label,
                    &w["used_percent"],
                    w["reset_at"].as_i64().and_then(|s| s.checked_mul(1000)),
                );
            }
        }
        "claude" => {
            for (name, label) in [
                ("five_hour", "5-hour limit"),
                ("seven_day", "Weekly"),
                ("seven_day_sonnet", "Weekly Sonnet"),
                ("seven_day_opus", "Weekly Opus"),
            ] {
                let w = &body[name];
                result.add(label, &w["utilization"], reset_time(&w["resets_at"]));
            }
        }
        "grok" if body["status"] == "ok" && body["partialFailure"].is_null() => {
            result.plan = plan(&body["plan"]);
            let period = body["period"].as_str().map(str::to_ascii_lowercase);
            let label = match period.as_deref() {
                Some("weekly" | "week") => "Weekly",
                Some("monthly" | "month") => "Monthly",
                _ => "Plan limit",
            };
            result.add(label, &body["usedPercent"], reset_time(&body["resetsAt"]));
        }
        "grok" => {
            let config = &body["config"];
            result.plan =
                plan(&config["subscriptionTier"]).or_else(|| plan(&body["subscriptionTier"]));
            let current = &config["currentPeriod"];
            let (start, end) = if let Some(end) = reset_time(&current["end"]) {
                (reset_time(&current["start"]), Some(end))
            } else {
                (
                    reset_time(&config["billingPeriodStart"]),
                    reset_time(&config["billingPeriodEnd"]),
                )
            };
            let weekly = start.zip(end).is_some_and(|(a, b)| b - a == 604_800_000);
            result.add(
                if weekly { "Weekly" } else { "Plan limit" },
                &config["creditUsagePercent"],
                end,
            );
        }
        _ => {}
    }
    result
}

struct Account {
    app: &'static str,
    id: Option<String>,
    label: Option<String>,
    home: Option<PathBuf>,
    on_plan: bool,
}

/// One account's limits, as the console reads them.
pub(super) struct Usage {
    on_plan: bool,
    value: Value,
}

fn home(var: &str, folder: &str) -> Option<PathBuf> {
    std::env::var_os(var)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| openremote_harness::paths::home_dir().map(|dir| dir.join(folder)))
}

async fn grok_cli(resolution: &Resolution) -> Option<Limits> {
    let mut cmd = match resolution {
        Resolution::Executable(program) => tokio::process::Command::new(program),
        Resolution::NodeScript { node, script } => {
            let mut cmd = tokio::process::Command::new(node);
            cmd.arg(script);
            cmd
        }
        Resolution::Unavailable => return None,
    };
    #[cfg(windows)]
    cmd.creation_flags(openremote_harness::creation_flags());
    cmd.args(["usage", "--json"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let output = tokio::time::timeout(Duration::from_secs(5), cmd.output())
        .await
        .ok()?
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let limits = parse("grok", &serde_json::from_slice(&output.stdout).ok()?);
    (!limits.windows.is_empty()).then_some(limits)
}

// Only send the provider's own sign-in to its fixed usage URL. Never proxy a
// raw provider response, credential, or error body back to the console.
async fn fetch(
    supervisor: &Supervisor,
    account: &Account,
    client: &reqwest::Client,
) -> Option<Limits> {
    let file = account.home.as_ref()?.join(if account.app == "claude" {
        ".credentials.json"
    } else {
        "auth.json"
    });
    if tokio::fs::metadata(&file).await.ok()?.len() > 256 * 1024 {
        return None;
    }
    let auth: Value = serde_json::from_slice(&tokio::fs::read(file).await.ok()?).ok()?;
    let request = match account.app {
        "codex" => {
            let tokens = &auth["tokens"];
            let mut req = client
                .get("https://chatgpt.com/backend-api/wham/usage")
                .bearer_auth(tokens["access_token"].as_str()?);
            if let Some(id) = tokens["account_id"].as_str() {
                req = req.header("ChatGPT-Account-Id", id);
            }
            req
        }
        "claude" => return fetch_claude(supervisor, client, &auth["claudeAiOauth"]).await,
        "grok" => {
            let key = auth
                .as_object()?
                .iter()
                .filter(|(scope, _)| scope.starts_with("https://auth.x.ai::"))
                .find_map(|(_, entry)| entry["key"].as_str().filter(|s| !s.is_empty()))
                .or_else(|| auth["https://accounts.x.ai/sign-in"]["key"].as_str())?;
            client
                .get("https://cli-chat-proxy.grok.com/v1/billing?format=credits")
                .header("x-xai-token-auth", "xai-grok-cli")
                .bearer_auth(key)
        }
        _ => return None,
    };
    let response = request.send().await.ok()?;
    if !response.status().is_success() {
        return None;
    }
    Some(parse(account.app, &response.json().await.ok()?))
}

async fn fetch_claude(
    supervisor: &Supervisor,
    client: &reqwest::Client,
    auth: &Value,
) -> Option<Limits> {
    let token = auth["accessToken"].as_str()?;
    // A sign-in change must never inherit the previous account's limits.
    let mut fingerprint = DefaultHasher::new();
    token.hash(&mut fingerprint);
    let credential = fingerprint.finish();
    let mut cache = supervisor.claude_usage.lock().await;
    let previous = cache
        .as_ref()
        .filter(|saved| saved.credential == credential);
    if let Some(saved) = previous.filter(|saved| saved.retry_at > Instant::now()) {
        return Some(saved.limits.clone());
    }
    let response = client
        .get("https://api.anthropic.com/api/oauth/usage")
        .header("anthropic-beta", "oauth-2025-04-20")
        .bearer_auth(token)
        .send()
        .await
        .ok()?;
    let (mut limits, delay) = match response.status() {
        reqwest::StatusCode::TOO_MANY_REQUESTS => {
            let mut limits = previous
                .map(|saved| saved.limits.clone())
                .unwrap_or_default();
            let delay = limits.rate_limited(
                response
                    .headers()
                    .get(reqwest::header::RETRY_AFTER)
                    .and_then(|value| value.to_str().ok()),
            );
            (limits, delay)
        }
        status if status.is_success() => (
            parse("claude", &response.json().await.ok()?),
            Duration::from_secs(60),
        ),
        _ => return None,
    };
    limits.plan = plan(&auth["subscriptionType"]);
    *cache = Some(ClaudeUsage {
        credential,
        retry_at: Instant::now() + delay,
        limits: limits.clone(),
    });
    Some(limits)
}

impl Supervisor {
    /// ChatGPT plan accounts are only told to this machine's own console.
    pub(crate) async fn app_usage(&self, local: bool) -> Value {
        let mut cache = self.usage_cache.lock().await;
        let fresh = cache
            .as_ref()
            .is_some_and(|(at, _)| at.elapsed() < Duration::from_secs(45));
        if !fresh {
            *cache = Some((Instant::now(), self.read_usage().await));
        }
        let rows = cache.iter().flat_map(|(_, rows)| rows);
        json!({ "accounts": rows
            .filter(|row| local || !row.on_plan)
            .map(|row| &row.value)
            .collect::<Vec<_>>() })
    }

    async fn read_usage(&self) -> Vec<Usage> {
        let installed = self.harnesses();
        let mut accounts = Vec::new();
        for (app, home) in [
            ("codex", home("CODEX_HOME", ".codex")),
            ("claude", openremote_claude::conversations::config_dir()),
            ("grok", home("GROK_HOME", ".grok")),
        ] {
            let Some(provider) = installed
                .iter()
                .find(|h| h.id == app && h.available && h.enabled)
            else {
                continue;
            };
            if provider.signed_in != Some(false) {
                accounts.push(Account {
                    app,
                    home,
                    id: None,
                    label: None,
                    on_plan: false,
                });
            }
            for (home, row) in self.accounts_with_usage(app) {
                accounts.push(Account {
                    app,
                    home: Some(home),
                    id: Some(row.id),
                    label: Some(row.label),
                    on_plan: row.auth_kind.is_some(),
                });
            }
        }
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .user_agent("RMA")
            .timeout(Duration::from_secs(7))
            .build()
            .ok();
        let client = client.as_ref();
        let probes = stream::iter(accounts)
            .map(|account| async move {
                let mut limits = None;
                // The command reads the App's existing sign-in.
                if account.app == "grok" && account.id.is_none() {
                    let backend = self.backend("grok");
                    if let Some(resolution) = backend.as_ref().and_then(backend_resolution) {
                        limits = grok_cli(resolution).await;
                    }
                }
                if let Some(client) = client.filter(|_| limits.is_none()) {
                    limits = fetch(self, &account, client).await;
                }
                let mut value = json!(limits.unwrap_or_default());
                value["app"] = json!(account.app);
                value["id"] = json!(account.id);
                value["label"] = json!(account.label);
                Usage {
                    on_plan: account.on_plan,
                    value,
                }
            })
            .buffered(6);
        probes.collect().await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn claude_throttling_preserves_last_limits_and_waits_for_retry_after() {
        let mut limits = parse("claude", &json!({"seven_day":{"utilization":37}}));
        let delay = limits.rate_limited(Some("420"));
        assert_eq!(delay, Duration::from_secs(420));
        assert_eq!(limits.status, Some("rate_limited"));
        assert_eq!(limits.windows[0].left, 63);
        assert_eq!(
            Limits::default().rate_limited(None),
            Duration::from_secs(300)
        );
    }

    #[test]
    fn codex_windows_and_zero_balance_without_raw_account_fields() {
        let data = parse(
            "codex",
            &json!({
                "plan_type":"plus", "email":"private", "credits":{"balance":"0.00"},
                "rate_limit":{"primary_window":{"used_percent":8,"limit_window_seconds":18000,"reset_at":2000000000},
                              "secondary_window":{"used_percent":41,"limit_window_seconds":604800}}
            }),
        );
        assert_eq!(data.windows[0].left, 92);
        assert_eq!(data.windows[0].reset, Some(2000000000000));
        assert_eq!(data.windows[1].label, "Weekly");
        assert_eq!(data.windows[1].left, 59);
        assert_eq!(data.credits, Some(0.0));
        assert!(!serde_json::to_string(&data).unwrap().contains("private"));
    }

    #[test]
    fn claude_skips_missing_windows_and_preserves_exhaustion() {
        let data = parse(
            "claude",
            &json!({"five_hour":{"utilization":100,"resets_at":"2033-05-18T03:33:20Z"},
            "seven_day":null,"seven_day_sonnet":{"utilization":null}}),
        );
        assert_eq!(data.windows.len(), 1);
        assert_eq!(data.windows[0].left, 0);
        assert_eq!(data.windows[0].reset, Some(2000000000000));
    }

    #[test]
    fn grok_recognizes_weekly_periods_without_guessing_from_time_remaining() {
        let cli = parse(
            "grok",
            &json!({"status":"ok","period":"WEEKLY","usedPercent":25}),
        );
        assert_eq!(cli.windows[0].label, "Weekly");
        let billing = parse(
            "grok",
            &json!({"config":{"creditUsagePercent":12,"currentPeriod":{
            "start":"2033-05-11T03:33:20Z","end":"2033-05-18T03:33:20Z"}}}),
        );
        assert_eq!(billing.windows[0].label, "Weekly");
        let unknown = parse(
            "grok",
            &json!({"config":{"creditUsagePercent":12,"currentPeriod":{
            "end":"2033-05-18T03:33:20Z"}}}),
        );
        assert_eq!(unknown.windows[0].label, "Plan limit");
    }

    #[test]
    fn grok_rejects_partial_cli_results_and_accepts_billing() {
        assert!(
            parse(
                "grok",
                &json!({"status":"ok","partialFailure":"offline","usedPercent":0})
            )
            .windows
            .is_empty()
        );
        let cli = parse(
            "grok",
            &json!({"status":"ok","partialFailure":null,"usedPercent":25,"period":"weekly"}),
        );
        assert_eq!(cli.windows[0].left, 75);
        let billing = parse(
            "grok",
            &json!({"config":{"creditUsagePercent":12,"currentPeriod":{"end":"2033-05-18T03:33:20Z"}}}),
        );
        assert_eq!(billing.windows[0].left, 88);
        assert_eq!(billing.windows[0].reset, Some(2000000000000));
    }

    #[tokio::test]
    async fn another_device_is_not_told_about_a_chatgpt_plan_account() {
        let dir = tempfile::tempdir().unwrap();
        let store = openremote_core::store::Store::open(dir.path().into()).unwrap();
        let supervisor = Supervisor::new(
            std::sync::Arc::new(std::sync::Mutex::new(store)),
            crate::registry::HarnessRegistry::none(),
        );
        let row = |on_plan: bool, label: &str| Usage {
            on_plan,
            value: json!({ "label": label }),
        };
        let rows = vec![row(false, "Work"), row(true, "My plan")];
        *supervisor.usage_cache.lock().await = Some((Instant::now(), rows));
        let here = supervisor.app_usage(true).await;
        assert_eq!(here["accounts"].as_array().unwrap().len(), 2);
        let there = supervisor.app_usage(false).await;
        assert_eq!(there, json!({ "accounts": [{ "label": "Work" }] }));
    }
}

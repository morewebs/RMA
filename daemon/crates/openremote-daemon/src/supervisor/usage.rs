//! Provider limits are account-wide, independent of chat context statistics.
use super::{Resolution, Supervisor, backend_resolution, lock_recovering};
use futures_util::{StreamExt, stream};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
    process::Stdio,
    time::{Duration, Instant},
};

#[derive(Clone, Serialize)]
struct Window {
    /// The whole name in one line, for a console that knows no `group` or `period`.
    label: String,
    /// The models it is for, or none when it is for all of them.
    group: Option<String>,
    /// How long it runs: `5h`, `daily`, `weekly` or `monthly`. None when the
    /// provider said nothing of the kind.
    period: Option<String>,
    left: u8,
    reset: Option<i64>,
}

#[derive(Clone, Default, Serialize)]
struct Limits {
    plan: Option<String>,
    credits: Option<f64>,
    windows: Vec<Window>,
    /// Why these are not from the last check, when they are not.
    #[serde(skip_serializing_if = "Option::is_none")]
    status: Option<&'static str>,
    /// When the provider last said them, in milliseconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    checked_at: Option<i64>,
}

/// The last limits of one sign-in, kept through checks that fail.
pub(super) struct LastLimits {
    owner: Option<u64>,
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

    fn add(
        &mut self,
        label: &str,
        group: Option<&str>,
        period: Option<&str>,
        used: &Value,
        reset: Option<i64>,
    ) {
        if let Some(pct) = used.as_f64().filter(|n| *n >= 0.0) {
            self.windows.push(Window {
                label: label.into(),
                group: group.map(Into::into),
                period: period.map(Into::into),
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
                let (label, period) = match w["limit_window_seconds"].as_i64() {
                    Some(604800) => ("Weekly".into(), Some("weekly".into())),
                    Some(86400) => ("Daily".into(), Some("daily".into())),
                    Some(s) if s > 0 && s % 3600 == 0 => (
                        format!("{}-hour limit", s / 3600),
                        Some(format!("{}h", s / 3600)),
                    ),
                    _ => (String::from(fallback), None),
                };
                result.add(
                    &label,
                    None,
                    period.as_deref(),
                    &w["used_percent"],
                    w["reset_at"].as_i64().and_then(|s| s.checked_mul(1000)),
                );
            }
        }
        "claude" => {
            for (name, label, group, period) in [
                ("five_hour", "5-hour limit", None, "5h"),
                ("seven_day", "Weekly", None, "weekly"),
                (
                    "seven_day_sonnet",
                    "Weekly Sonnet",
                    Some("Sonnet"),
                    "weekly",
                ),
                ("seven_day_opus", "Weekly Opus", Some("Opus"), "weekly"),
            ] {
                let w = &body[name];
                let reset = reset_time(&w["resets_at"]);
                result.add(label, group, Some(period), &w["utilization"], reset);
            }
        }
        "grok" if body["status"] == "ok" && body["partialFailure"].is_null() => {
            result.plan = plan(&body["plan"]);
            let period = body["period"].as_str().map(str::to_ascii_lowercase);
            let (label, period) = match period.as_deref() {
                Some("weekly" | "week") => ("Weekly", Some("weekly")),
                Some("monthly" | "month") => ("Monthly", Some("monthly")),
                _ => ("Plan limit", None),
            };
            let reset = reset_time(&body["resetsAt"]);
            result.add(label, None, period, &body["usedPercent"], reset);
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
                None,
                weekly.then_some("weekly"),
                &config["creditUsagePercent"],
                end,
            );
        }
        "agy" => {
            let Some(groups) = body["command"]["data"]["groups"].as_array() else {
                return result;
            };
            let multi = groups.len() > 1;
            for group in groups {
                let group_name = group["name"].as_str().unwrap_or("").trim();
                let Some(buckets) = group["buckets"].as_array() else {
                    continue;
                };
                for bucket in buckets {
                    let Some(frac) = bucket["remaining_fraction"]
                        .as_f64()
                        .filter(|n| n.is_finite() && (0.0..=1.0).contains(n))
                    else {
                        continue;
                    };
                    let (base, period) = match bucket["window"].as_str() {
                        Some("5h") => ("5-hour limit", Some("5h")),
                        Some("weekly") => ("Weekly", Some("weekly")),
                        window => (
                            bucket["name"].as_str().unwrap_or("Limit"),
                            window.filter(|w| matches!(*w, "daily" | "monthly")),
                        ),
                    };
                    let label = if multi && !group_name.is_empty() {
                        format!("{group_name} {base}")
                    } else {
                        base.to_string()
                    };
                    result.windows.push(Window {
                        label,
                        group: (!group_name.is_empty()).then(|| group_name.to_string()),
                        period: period.map(Into::into),
                        left: (frac * 100.0).clamp(0.0, 100.0).round() as u8,
                        reset: reset_time(&bucket["reset_time"]),
                    });
                }
            }
        }
        "muse" => {
            result.plan = plan(&body["tierName"]);
            let usage = &body["usage"];
            let window = &usage["window"];
            let (label, period) = match window["windowDurationMins"].as_i64() {
                Some(mins) if mins > 0 && mins % 60 == 0 => (
                    format!("{}-hour limit", mins / 60),
                    Some(format!("{}h", mins / 60)),
                ),
                _ => ("Plan limit".to_string(), None),
            };
            result.add(
                &label,
                None,
                period.as_deref(),
                &window["usedPercent"],
                window["resetsAtMs"].as_i64(),
            );
            let weekly = &usage["weekly"];
            result.add(
                "Weekly",
                None,
                Some("weekly"),
                &weekly["usedPercent"],
                weekly["resetsAtMs"].as_i64(),
            );
        }
        _ => {}
    }
    result
}

pub(super) struct Account {
    pub(super) app: &'static str,
    pub(super) id: Option<String>,
    label: Option<String>,
    pub(super) home: Option<PathBuf>,
    on_plan: bool,
}

impl Account {
    /// The sign-in Codex itself keeps, and what may be asked with it.
    pub(super) fn own_codex() -> Self {
        Self {
            app: "codex",
            id: None,
            label: None,
            home: openremote_codex::own_home(),
            on_plan: false,
        }
    }
}

/// What the provider made of a saved login.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LoginSaid {
    Accepted,
    /// The token in it was refused. A renewal may still get another.
    Refused,
    /// No connection, or an answer that is not about the login.
    Unclear,
}

/// Ask the provider with the login saved in `home`. That spends nothing: the
/// token that renews a login is not sent.
pub(super) async fn login_said(app: &str, home: &Path) -> LoginSaid {
    let Some(login) = login(app, home).await else {
        return LoginSaid::Unclear;
    };
    let Some(client) = client() else {
        return LoginSaid::Unclear;
    };
    match ask_provider(app, &client, &login).await {
        Heard::Limits(_) => LoginSaid::Accepted,
        Heard::Refused => LoginSaid::Refused,
        Heard::Later(_) | Heard::Offline | Heard::Nothing => LoginSaid::Unclear,
    }
}

fn client() -> Option<reqwest::Client> {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("RMA")
        .timeout(Duration::from_secs(7))
        .build()
        .ok()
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

/// What a check came to.
enum Heard {
    Limits(Limits),
    /// The wait its service asked for.
    Later(Option<String>),
    /// The service does not take the login.
    Refused,
    /// The service could not be reached.
    Offline,
    /// It was reached and said nothing of use, or there was nobody to ask.
    Nothing,
}

/// The last limits outlive a check that failed: a dropped connection says
/// nothing about the plan. Answers how long until the next check, too.
fn settle(heard: Heard, last: Option<Limits>) -> (Limits, Duration) {
    let mut kept = last.unwrap_or_default();
    match heard {
        Heard::Limits(mut limits) => {
            limits.checked_at = Some(chrono::Utc::now().timestamp_millis());
            (limits, Duration::from_secs(60))
        }
        Heard::Later(wait) => {
            let delay = kept.rate_limited(wait.as_deref());
            (kept, delay)
        }
        Heard::Offline => {
            kept.status = Some("offline");
            (kept, OFFLINE_REST)
        }
        Heard::Refused | Heard::Nothing => {
            kept.status = Some("stale");
            (kept, Duration::from_secs(45))
        }
    }
}

/// Soon, so that the limits are back shortly after the connection is.
const OFFLINE_REST: Duration = Duration::from_secs(15);

/// One request to a provider's fixed usage URL, with that provider's own
/// sign-in. Never proxy a raw provider response, credential, or error body
/// back to the console.
async fn ask(app: &str, request: reqwest::RequestBuilder) -> Heard {
    let again = request.try_clone();
    let response = match (request.send().await, again) {
        (Ok(response), _) => response,
        // A connection that broke off often works at once the second time.
        (Err(error), Some(again)) if !error.is_timeout() => match again.send().await {
            Ok(response) => response,
            Err(_) => return Heard::Offline,
        },
        (Err(_), _) => return Heard::Offline,
    };
    if response.status() == reqwest::StatusCode::TOO_MANY_REQUESTS {
        let wait = response.headers().get(reqwest::header::RETRY_AFTER);
        return Heard::Later(wait.and_then(|wait| Some(wait.to_str().ok()?.to_owned())));
    }
    if response.status() == reqwest::StatusCode::UNAUTHORIZED {
        return Heard::Refused;
    }
    if !response.status().is_success() {
        return Heard::Nothing;
    }
    let Ok(body) = response.bytes().await else {
        return Heard::Offline;
    };
    match serde_json::from_slice(&body) {
        Ok(body) => Heard::Limits(parse(app, &body)),
        Err(_) => Heard::Nothing,
    }
}

/// The login an App keeps in a file. On macOS Claude Code has none.
async fn login(app: &str, home: &Path) -> Option<Value> {
    let file = home.join(if app == "claude" {
        ".credentials.json"
    } else {
        "auth.json"
    });
    if tokio::fs::metadata(&file).await.ok()?.len() > 256 * 1024 {
        return None;
    }
    let mut login: Value = serde_json::from_slice(&tokio::fs::read(file).await.ok()?).ok()?;
    match app {
        "claude" => Some(login["claudeAiOauth"].take()),
        "codex" => Some(login["tokens"].take()),
        _ => {
            let named = login.as_object()?.iter().find(|(scope, entry)| {
                scope.starts_with("https://auth.x.ai::")
                    && entry["key"].as_str().is_some_and(|key| !key.is_empty())
            });
            named
                .map(|(_, entry)| entry.clone())
                .or_else(|| login.get("https://accounts.x.ai/sign-in").cloned())
        }
    }
}

/// Whose limits these are. A sign-in change must never inherit the limits of
/// the account before it, and a renewed token must not lose its own.
fn owner(app: &str, login: &Value) -> Option<u64> {
    let (names, token): (&[&str], _) = match app {
        "claude" => (&["accountUuid", "organizationUuid"], "accessToken"),
        "codex" => (&["account_id"], "access_token"),
        _ => (&["user_id"], "key"),
    };
    let named = names
        .iter()
        .map(|name| login[name].as_str())
        .collect::<Option<Vec<_>>>();
    let who = match named {
        Some(who) => who,
        None => vec![login[token].as_str()?],
    };
    let mut owner = DefaultHasher::new();
    who.hash(&mut owner);
    Some(owner.finish())
}

/// Asks the provider with the login's own token.
async fn ask_provider(app: &str, client: &reqwest::Client, login: &Value) -> Heard {
    let request = match app {
        "claude" => {
            let expired = login["expiresAt"]
                .as_i64()
                .is_some_and(|at| at <= chrono::Utc::now().timestamp_millis());
            let Some(token) = login["accessToken"].as_str().filter(|_| !expired) else {
                return Heard::Nothing;
            };
            client
                .get("https://api.anthropic.com/api/oauth/usage")
                .header("anthropic-beta", "oauth-2025-04-20")
                .bearer_auth(token)
        }
        "codex" => {
            let Some(token) = login["access_token"].as_str() else {
                return Heard::Nothing;
            };
            let request = client
                .get("https://chatgpt.com/backend-api/wham/usage")
                .bearer_auth(token);
            match login["account_id"].as_str() {
                Some(id) => request.header("ChatGPT-Account-Id", id),
                None => request,
            }
        }
        _ => {
            let Some(key) = login["key"].as_str() else {
                return Heard::Nothing;
            };
            client
                .get("https://cli-chat-proxy.grok.com/v1/billing?format=credits")
                .header("x-xai-token-auth", "xai-grok-cli")
                .bearer_auth(key)
        }
    };
    let mut heard = ask(app, request).await;
    if let Heard::Limits(limits) = &mut heard {
        if app == "claude" {
            limits.plan = plan(&login["subscriptionType"]);
        }
    }
    heard
}

impl Supervisor {
    /// ChatGPT plan accounts are only told to this machine's own console.
    /// `refresh` is a person asking for new ones now.
    pub(crate) async fn app_usage(&self, local: bool, refresh: bool) -> Value {
        let mut cache = self.usage_cache.lock().await;
        let good_for = match &*cache {
            // Two consoles, or two clicks, share one check.
            _ if refresh => Duration::from_secs(3),
            Some((_, rows)) if rows.iter().any(|row| row.value["status"] == "offline") => {
                OFFLINE_REST
            }
            _ => Duration::from_secs(45),
        };
        let fresh = cache
            .as_ref()
            .is_some_and(|(at, _)| at.elapsed() < good_for);
        if !fresh {
            let rows = self.read_usage(refresh).await;
            *cache = Some((Instant::now(), rows));
        }
        let rows = cache.iter().flat_map(|(_, rows)| rows);
        json!({ "accounts": rows
            .filter(|row| local || !row.on_plan)
            .map(|row| &row.value)
            .collect::<Vec<_>>() })
    }

    async fn limits(
        &self,
        account: &Account,
        client: Option<&reqwest::Client>,
        refresh: bool,
    ) -> Limits {
        let Some(home) = account.home.as_deref() else {
            return Limits::default();
        };
        let claude = account.app == "claude";
        let agy = account.app == "agy";
        // Of Claude Code only the existing sign-in's login is read, never an
        // added account's. Antigravity and Muse Code are asked via their own
        // CLIs, never by reading their token files here.
        let muse = account.app == "muse";
        let login = if agy || muse || (claude && account.id.is_some()) {
            None
        } else {
            login(account.app, home).await
        };
        let owner = login.as_ref().and_then(|login| owner(account.app, login));
        let key = (account.app, account.id.clone());
        let last = {
            let saved = lock_recovering(&self.last_limits);
            let last = saved.get(&key).filter(|last| last.owner == owner);
            // A person who asks does not wait, but a service that said when to
            // come back is still not asked before.
            let resting = last.is_some_and(|last| {
                last.retry_at > Instant::now()
                    && (!refresh || last.limits.status == Some("rate_limited"))
            });
            match last {
                Some(last) if resting => return last.limits.clone(),
                last => last.map(|last| last.limits.clone()),
            }
        };
        let mut heard = Heard::Nothing;
        // The command reads the App's existing sign-in.
        if account.app == "grok" && account.id.is_none() {
            let backend = self.backend("grok");
            if let Some(resolution) = backend.as_ref().and_then(backend_resolution) {
                if let Some(limits) = grok_cli(resolution).await {
                    heard = Heard::Limits(limits);
                }
            }
        }
        if let (Heard::Nothing, Some(client), Some(login)) = (&heard, client, &login) {
            heard = ask_provider(account.app, client, login).await;
        }
        let mut rest = Duration::ZERO;
        // Its token ran out, is in the Keychain, or belongs to an account.
        // With no connection Claude Code could not say either.
        if claude && matches!(heard, Heard::Nothing | Heard::Refused) {
            heard = self.ask_claude_code(account, home).await;
            // That starts a program, so not every minute.
            rest = Duration::from_secs(180);
        }
        if agy && matches!(heard, Heard::Nothing) {
            heard = self.ask_agy(account).await;
            // That starts a program, so not every minute.
            rest = Duration::from_secs(180);
        }
        if muse {
            heard = self.ask_muse(account).await;
            // That starts a program, so not every minute.
            rest = Duration::from_secs(180);
        }
        // Usage is asked for every minute, the renewal not that often.
        if account.app == "codex" && !account.on_plan && matches!(heard, Heard::Refused) {
            self.codex_login_refused(account.id.clone(), home.to_path_buf());
            rest = Duration::from_secs(180);
        }
        let (limits, delay) = settle(heard, last);
        lock_recovering(&self.last_limits).insert(
            key,
            LastLimits {
                owner,
                retry_at: Instant::now() + delay.max(rest),
                limits: limits.clone(),
            },
        );
        limits
    }

    async fn ask_claude_code(&self, account: &Account, home: &Path) -> Heard {
        let launch = match &account.id {
            Some(_) => match self.claude_account_launch(home) {
                Some(launch) => Some(launch),
                // Without it the existing sign-in would answer.
                None => return Heard::Nothing,
            },
            None => None,
        };
        let backend = self.backend("claude");
        let Some(resolution) = backend.as_ref().and_then(backend_resolution) else {
            return Heard::Nothing;
        };
        match openremote_claude::usage::usage(resolution, launch.as_ref(), home).await {
            Some(said) => {
                let mut limits = parse("claude", &said["rate_limits"]);
                limits.plan = plan(&said["subscription_type"]);
                Heard::Limits(limits)
            }
            None => Heard::Nothing,
        }
    }

    async fn ask_agy(&self, account: &Account) -> Heard {
        let launch = match &account.id {
            Some(id) => match self.account_launch("agy", Some(id), None) {
                Ok(Some(launch)) => Some(launch),
                // Without it the existing sign-in would answer.
                _ => return Heard::Nothing,
            },
            None => None,
        };
        let backend = self.backend("agy");
        let Some(resolution) = backend.as_ref().and_then(backend_resolution) else {
            return Heard::Nothing;
        };
        match openremote_agy::driver::usage(resolution, launch.as_ref()).await {
            Some(said) => {
                let limits = parse("agy", &said);
                if limits.windows.is_empty() {
                    Heard::Nothing
                } else {
                    Heard::Limits(limits)
                }
            }
            None => Heard::Nothing,
        }
    }

    async fn ask_muse(&self, account: &Account) -> Heard {
        let launch = match &account.id {
            Some(id) => match self.account_launch("muse", Some(id), None) {
                Ok(Some(launch)) => Some(launch),
                // Without it the existing sign-in would answer.
                _ => return Heard::Nothing,
            },
            None => None,
        };
        let backend = self.backend("muse");
        let Some(resolution) = backend.as_ref().and_then(backend_resolution) else {
            return Heard::Nothing;
        };
        let asked = openremote_muse::usage(resolution, launch.as_ref());
        let Ok(Ok(said)) = tokio::time::timeout(Duration::from_secs(30), asked).await else {
            return Heard::Nothing;
        };
        let limits = parse("muse", &said);
        // A login with a key has no plan, and so no limits.
        if limits.windows.is_empty() {
            Heard::Nothing
        } else {
            Heard::Limits(limits)
        }
    }

    async fn read_usage(&self, refresh: bool) -> Vec<Usage> {
        let installed = self.harnesses();
        let mut accounts = Vec::new();
        for (app, home) in [
            ("codex", openremote_codex::own_home()),
            ("claude", openremote_claude::conversations::config_dir()),
            ("grok", home("GROK_HOME", ".grok")),
            (
                "agy",
                openremote_harness::paths::home_dir().map(|dir| dir.join(".gemini")),
            ),
            ("muse", home("XDG_CONFIG_HOME", ".config")),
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
        let client = client();
        let client = client.as_ref();
        let probes = stream::iter(accounts)
            .map(|account| async move {
                let mut value = json!(self.limits(&account, client, refresh).await);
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
    fn a_failed_check_keeps_the_last_limits_and_says_so() {
        let said = parse("claude", &json!({"seven_day":{"utilization":82}}));
        let (good, _) = settle(Heard::Limits(said.clone()), None);
        assert!(good.checked_at.is_some());
        for (heard, status) in [
            (Heard::Nothing, "stale"),
            (Heard::Refused, "stale"),
            (Heard::Offline, "offline"),
        ] {
            let (kept, _) = settle(heard, Some(good.clone()));
            assert_eq!(kept.windows[0].left, 18);
            assert_eq!(kept.status, Some(status));
            assert_eq!(kept.checked_at, good.checked_at, "still that old");
            // The next one that works takes the word back.
            assert_eq!(
                settle(Heard::Limits(said.clone()), Some(kept)).0.status,
                None
            );
        }
        let (none, _) = settle(Heard::Offline, None);
        assert!(none.windows.is_empty() && none.checked_at.is_none());
        assert_eq!(none.status, Some("offline"));
    }

    #[test]
    fn limits_stay_with_their_account_when_its_token_is_renewed() {
        for (app, token, names) in [
            (
                "claude",
                "accessToken",
                vec!["accountUuid", "organizationUuid"],
            ),
            ("codex", "access_token", vec!["account_id"]),
            ("grok", "key", vec!["user_id"]),
        ] {
            let login = |key: &str, who: &str| {
                let mut login = json!({ token: key });
                for name in &names {
                    login[*name] = json!(who);
                }
                login
            };
            let first = owner(app, &login("one", "a"));
            assert!(first.is_some(), "{app}");
            assert_eq!(first, owner(app, &login("two", "a")), "{app}");
            assert_ne!(first, owner(app, &login("one", "b")), "{app}");
            // A login that names nobody goes by its token.
            assert_ne!(
                owner(app, &json!({ token: "one" })),
                owner(app, &json!({ token: "two" })),
                "{app}"
            );
            assert_eq!(owner(app, &json!({})), None, "{app}");
        }
    }

    #[tokio::test]
    async fn a_service_that_cannot_be_reached_is_an_outage_and_no_answer() {
        let client = reqwest::Client::new();
        // Taken and let go, so nothing listens there.
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let nobody = client.get(format!("http://127.0.0.1:{port}/"));
        assert!(matches!(ask("codex", nobody).await, Heard::Offline));
    }

    #[tokio::test]
    async fn an_expired_claude_token_is_never_sent() {
        let client = reqwest::Client::new();
        let login = json!({"accessToken": "made-up", "expiresAt": 1000});
        let heard = ask_provider("claude", &client, &login).await;
        assert!(matches!(heard, Heard::Nothing));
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
        assert_eq!(data.windows[0].period.as_deref(), Some("5h"));
        assert_eq!(data.windows[1].period.as_deref(), Some("weekly"));
        assert!(data.windows.iter().all(|w| w.group.is_none()));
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
    fn claude_says_which_models_a_limit_is_for() {
        let data = parse(
            "claude",
            &json!({"seven_day":{"utilization":1},"seven_day_opus":{"utilization":2}}),
        );
        assert_eq!(data.windows[0].group, None);
        assert_eq!(data.windows[1].group.as_deref(), Some("Opus"));
        assert_eq!(data.windows[1].period.as_deref(), Some("weekly"));
        assert_eq!(data.windows[1].label, "Weekly Opus");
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
        assert_eq!(unknown.windows[0].period, None);
        assert_eq!(billing.windows[0].period.as_deref(), Some("weekly"));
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

    #[test]
    fn agy_parses_five_hour_and_weekly_buckets_and_skips_missing_fraction() {
        let single = json!({
            "status": "SUCCESS",
            "command": {
                "name": "usage",
                "data": {
                    "groups": [{
                        "name": "Gemini Models",
                        "buckets": [
                            {"window": "weekly", "remaining_fraction": 0.9834, "reset_time": "2033-05-18T03:33:20Z"},
                            {"window": "5h", "remaining_fraction": 0.9536, "reset_time": "2033-05-11T08:00:00Z"},
                            {"window": "daily", "name": "Daily Limit"}
                        ]
                    }]
                }
            }
        });
        let data = parse("agy", &single);
        assert_eq!(data.windows.len(), 2);
        assert_eq!(data.windows[0].label, "Weekly");
        assert_eq!(data.windows[0].left, 98);
        assert_eq!(data.windows[0].reset, Some(2000000000000));
        assert_eq!(data.windows[1].label, "5-hour limit");
        assert_eq!(data.windows[1].left, 95);

        let multi = json!({
            "command": {
                "data": {
                    "groups": [
                        {"name": "Gemini Models", "buckets": [{"window": "5h", "remaining_fraction": 0.8}]},
                        {"name": "Other Models", "buckets": [{"window": "weekly", "remaining_fraction": 0.5}]}
                    ]
                }
            }
        });
        let data = parse("agy", &multi);
        assert_eq!(data.windows[0].label, "Gemini Models 5-hour limit");
        assert_eq!(data.windows[0].left, 80);
        assert_eq!(data.windows[1].label, "Other Models Weekly");
        assert_eq!(data.windows[0].group.as_deref(), Some("Gemini Models"));
        assert_eq!(data.windows[0].period.as_deref(), Some("5h"));
        let sent = serde_json::to_value(&data.windows[1]).unwrap();
        assert_eq!(
            sent,
            json!({
                "label": "Other Models Weekly", "group": "Other Models", "period": "weekly",
                "left": 50, "reset": null
            })
        );
        assert_eq!(data.windows[1].left, 50);
    }

    #[test]
    fn muse_has_a_five_hour_and_a_weekly_limit() {
        let data = parse(
            "muse",
            &json!({
                "tierName": "Power",
                "subscriptionActive": true,
                "usage": {
                    "window": {"usedPercent": 42, "resetsAtMs": 2000000000000_i64, "windowDurationMins": 300},
                    "weekly": {"usedPercent": 7, "resetsAtMs": 2000500000000_i64},
                },
            }),
        );
        assert_eq!(data.plan.as_deref(), Some("Power"));
        let rows = data.windows.iter().map(|row| {
            (
                row.label.as_str(),
                row.period.as_deref(),
                row.left,
                row.reset,
            )
        });
        assert!(rows.eq([
            ("5-hour limit", Some("5h"), 58, Some(2000000000000)),
            ("Weekly", Some("weekly"), 93, Some(2000500000000)),
        ]));
        // A login with a key has no plan.
        assert!(
            parse("muse", &json!({"subscriptionActive": false}))
                .windows
                .is_empty()
        );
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
        let here = supervisor.app_usage(true, false).await;
        assert_eq!(here["accounts"].as_array().unwrap().len(), 2);
        let there = supervisor.app_usage(false, false).await;
        assert_eq!(there, json!({ "accounts": [{ "label": "Work" }] }));
    }
}

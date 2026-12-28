//! Harness sign-in on this machine - each App's own login command or
//! OAuth PKCE flow, relayed. RMA asks for the authorization URL without a
//! browser opening, so the person chooses where it opens. The login waits for callback completion or pasted
//! code/redirect URL; the daemon streams sanitized lines to the console and
//! feeds the human's answers through. When sign-in finishes, the supervisor
//! re-asks each App's own status.

use std::collections::HashMap;
use std::future::Future;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use openremote_core::fsx::{create_private_dir, write_private};
use openremote_harness::Resolution;
use sha2::{Digest as _, Sha256};

const PI_AUTHORIZE_URL: &str = "https://auth.openai.com/api/accounts/authorize";
const PI_TOKEN_URL: &str = "https://auth.openai.com/api/accounts/oauth/token";
const PI_DYNAMIC_CLIENT_ID: &str = "dynamic_agent_client";
const PI_AGENT_NAME_HINT: &str = "Pi";
const PI_RESOURCE: &str = "https://api.openai.com/v1";
const PI_SCOPE: &str =
    "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct";
const PI_CALLBACK_ADDR: &str = "127.0.0.1:1455";
const PI_CALLBACK_PATH: &str = "/auth/callback";
/// Whose login an added Pi account's `auth.json` holds, which that file does
/// not say: `iss`, `sub` and the `clientId` they signed in with.
pub(crate) const PI_IDENTITY_FILE: &str = "rma-identity.json";

/// (harness id, login argv) - each CLI's own words, verbatim.
const LOGINS: &[(&str, &[&str])] = &[
    ("claude", &["auth", "login"]),
    ("codex", &["login"]),
    ("grok", &["login"]),
    (
        "opencode",
        &[
            "--standalone",
            "auth",
            "login",
            "openai",
            "--method",
            "chatgpt-token-sharing",
        ],
    ),
    ("freehand", &["login", "--no-browser"]),
];

/// Whether this harness has a sign-in flow the daemon can drive - either via
/// its CLI login command, a built-in OAuth PKCE flow (`pi`) or a login over
/// its own protocol (`muse`).
pub fn login_supported(harness_id: &str) -> bool {
    matches!(harness_id, "pi" | "muse") || LOGINS.iter().any(|(id, _)| *id == harness_id)
}

/// The login argv for a harness, in its own words.
pub fn login_argv(harness_id: &str) -> Option<&'static [&'static str]> {
    LOGINS
        .iter()
        .find(|(id, _)| *id == harness_id)
        .map(|(_, argv)| *argv)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CodexSignInMethod {
    DeviceCode,
    BrowserOauth,
    ChatgptPlan,
}

impl CodexSignInMethod {
    fn args(self) -> &'static [&'static str] {
        match self {
            Self::DeviceCode => &["login", "--device-auth"],
            // `codex login` always opens a browser. The server only answers
            // with the page.
            Self::BrowserOauth => &["app-server", "--listen", "stdio://"],
            Self::ChatgptPlan => &[],
        }
    }

    pub fn failure(self) -> String {
        match self {
            Self::DeviceCode => "Codex could not finish device sign-in. Check that device code sign-in is enabled for your ChatGPT account and try again.",
            Self::BrowserOauth => "Codex could not finish browser sign-in. Use a browser on this machine or try a device code.",
            Self::ChatgptPlan => "Couldn't finish connecting your ChatGPT plan.",
        }
        .into()
    }
}

/// How a sign-in run surfaces to the console.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct SignInView {
    pub running: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub method: Option<CodexSignInMethod>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
    /// The harness's own words so far, ANSI escapes stripped.
    #[serde(default)]
    pub lines: Vec<String>,
    /// The page the App asked this machine to open, caught instead of opened.
    /// It returns to a server on this machine, so no code has to be pasted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page: Option<String>,
    /// Until then, a printed link waits for the better page to arrive.
    #[serde(skip)]
    page_due: Option<Instant>,
    /// An account's run that is over. What its App still says is dropped.
    #[serde(skip)]
    closed: bool,
    /// What the person pastes is the address their browser ended on, which
    /// has the code in it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub pastes_address: bool,
    /// An API key can be pasted instead of signing in on the page. Only this
    /// machine's own console is told, because a key is not taken from others.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub takes_key: bool,
    /// Set when the run settled: `(ok, the CLI's own closing words)`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub done: Option<SignInDone>,
}

impl SignInView {
    pub fn visible_to(&self, allow_browser: bool) -> bool {
        allow_browser
            || !matches!(
                self.method,
                Some(CodexSignInMethod::BrowserOauth | CodexSignInMethod::ChatgptPlan)
            )
    }

    pub fn conflicts_with(&self, method: CodexSignInMethod) -> bool {
        self.running
            && (self.method == Some(CodexSignInMethod::BrowserOauth)
                || method == CodexSignInMethod::BrowserOauth)
    }
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct SignInDone {
    pub ok: bool,
    pub text: String,
}

/// Ten minutes, then the run is failed - the install contract: the
/// human is present, not walked away.
const TIMEOUT: Duration = Duration::from_secs(600);

/// What a run does with the line the person pastes.
enum Takes {
    /// The App's prompt reads it.
    Line,
    /// The address of Pi's page, which RMA itself waits for. It brings this
    /// state back. `whole` refuses a code without it.
    PiAddress { state: String, whole: bool },
    /// The page returns to a port of this machine that the App listens on. A
    /// browser on another machine can't get there, so RMA takes the address
    /// there ([`return_to_app`]).
    AppAddress,
    /// An API key of Meta, in place of the sign-in on its page.
    MetaKey,
}

const NOT_A_KEY: &str = "Paste a Meta API key.";
const KEY_FROM_AFAR: &str =
    "A key can only be pasted on the computer Muse Code runs on. Sign in on the page instead.";

const NOT_WAITING: &str = "This sign-in is not waiting for a code.";
const OTHER_SIGN_IN: &str =
    "This address is from another sign-in. Paste the one your browser shows after this one.";

/// One piped login run. The supervisor owns the child; the console polls
/// `SignInView` and feeds lines through the stdin sender.
pub struct SignInRun {
    /// The transcript plus the settled state, appended by the reader
    /// tasks, read by the state view.
    pub state: std::sync::Mutex<SignInView>,
    /// Feeds a line to the CLI's stdin (claude's pasted code). `None`
    /// once the CLI closed its side or the run settled.
    pub stdin: tokio::sync::mpsc::Sender<String>,
    /// Stop signal - the reaper kills the login child when it fires. A
    /// permit is stored, so a stop that lands before the reaper reaches
    /// its wait still takes effect.
    stop: tokio::sync::Notify,
    device_fallback: tokio::sync::Notify,
    codex_finished: Finished,
    takes: Takes,
}

/// The answer Codex's server gives when its sign-in ends.
#[derive(Default)]
struct Finished {
    signed_in: AtomicBool,
    settled: tokio::sync::Notify,
}

impl SignInRun {
    pub(crate) fn chatgpt_plan(url: String) -> std::sync::Arc<Self> {
        std::sync::Arc::new(Self {
            state: std::sync::Mutex::new(SignInView {
                running: true,
                method: Some(CodexSignInMethod::ChatgptPlan),
                lines: vec![url],
                ..Default::default()
            }),
            stdin: tokio::sync::mpsc::channel(1).0,
            stop: tokio::sync::Notify::new(),
            device_fallback: tokio::sync::Notify::new(),
            codex_finished: Finished::default(),
            takes: Takes::Line,
        })
    }

    pub fn view(&self) -> SignInView {
        let mut view = self.state.lock().expect("signin state lock").clone();
        // Showing the printed link first would swap it under the person's hand.
        let page_may_come =
            view.page.is_none() && view.page_due.is_some_and(|due| Instant::now() < due);
        if view.running && page_may_come {
            if let Some(link) = view.lines.iter().position(|line| line.contains("https://")) {
                view.lines.truncate(link);
            }
        }
        view
    }

    /// Resolves with whether Codex signed in, once its server says so or ends.
    pub async fn codex_finished(&self) -> bool {
        self.codex_finished.settled.notified().await;
        self.codex_finished.signed_in.load(Ordering::SeqCst)
    }

    /// Takes the line the person pasted, or says why not. `here` is this
    /// machine's own console, the only one a key is taken from.
    pub async fn give(&self, line: &str, here: bool) -> Result<(), String> {
        let words = {
            let state = self.state.lock().expect("signin state lock");
            if state.done.is_some() {
                return Err(NOT_WAITING.into());
            }
            let mut words = state.lines.clone();
            words.extend(state.page.clone());
            words
        };
        match &self.takes {
            Takes::Line => {}
            Takes::PiAddress { state, whole } => {
                pi_return(line, state, *whole)?;
            }
            Takes::AppAddress => return return_to_app(&words, line).await,
            // The code of the page or its address is no key.
            Takes::MetaKey => {
                if !here {
                    return Err(KEY_FROM_AFAR.into());
                }
                let key = line.trim();
                let shown = words.iter().any(|word| word.ends_with(&format!(" {key}")));
                if key.is_empty()
                    || shown
                    || key.contains("://")
                    || key.contains(char::is_whitespace)
                {
                    return Err(NOT_A_KEY.into());
                }
            }
        }
        self.feed(line).map_err(|_| NOT_WAITING.into())
    }

    fn feed(&self, line: &str) -> Result<(), String> {
        if self.state.lock().expect("signin state lock").done.is_some() {
            return Err("this sign-in already finished".to_string());
        }
        self.stdin
            .try_send(format!("{line}\n"))
            .map_err(|_| "the harness's login prompt is no longer reading".to_string())
    }

    /// Ask the reaper to kill the login child. A human who abandoned the
    /// browser flow should not wait out the timeout to try again.
    pub fn stop(&self) {
        self.stop.notify_one();
    }

    /// Resolves when a stop was asked - the reaper races it against the
    /// child's own exit. (Notify::notified borrows the Notify, so the
    /// future rides inside the reaper's select; the guard is dropped
    /// before it.)
    pub fn stopped(&self) -> impl std::future::Future<Output = ()> + '_ {
        self.stop.notified()
    }

    pub fn device_fallback(&self) -> impl std::future::Future<Output = ()> + '_ {
        self.device_fallback.notified()
    }

    pub fn finish_managed(&self, result: Result<(), String>) {
        self.finish_account("Codex", result);
    }

    /// Settles an account's run. The App's words go: they may hold a link or
    /// a code that is nobody's any more.
    pub fn finish_account(&self, app: &str, result: Result<(), String>) {
        let mut state = self.state.lock().expect("signin state lock");
        state.lines.clear();
        state.page = None;
        state.takes_key = false;
        state.closed = true;
        state.running = false;
        state.done = Some(match result {
            Ok(()) => SignInDone {
                ok: true,
                text: format!("Signed in to {app}."),
            },
            Err(text) => SignInDone { ok: false, text },
        });
    }
}

/// Where the sign-in page an App printed returns to, and the state it sends
/// along. Only an address on this machine counts.
fn way_back(words: &[String]) -> Option<(reqwest::Url, String)> {
    words
        .iter()
        .flat_map(|line| line.split_whitespace())
        .filter(|word| word.starts_with("https://"))
        .find_map(|word| {
            let page = reqwest::Url::parse(word).ok()?;
            let back = reqwest::Url::parse(&one_value(&page, "redirect_uri")?).ok()?;
            let bare = back.username().is_empty()
                && back.password().is_none()
                && back.query().is_none()
                && back.fragment().is_none();
            let here = back.scheme() == "http"
                && back.host_str() == Some("127.0.0.1")
                && back.port().is_some();
            (bare && here).then_some((back, one_value(&page, "state")?))
        })
}

/// A value the address has once, and that is not empty.
fn one_value(address: &reqwest::Url, name: &str) -> Option<String> {
    let mut values = address.query_pairs().filter(|(key, _)| key == name);
    let (_, value) = values.next()?;
    (values.next().is_none() && !value.is_empty()).then(|| value.into_owned())
}

/// Hands the address a browser on another machine ended on to the App that
/// waits for it here. It goes nowhere but to the port and path in the page
/// the App itself printed, and only for that page's own sign-in. The address
/// has a code in it, so no error repeats it.
async fn return_to_app(words: &[String], pasted: &str) -> Result<(), String> {
    let Some((mut back, state)) = way_back(words) else {
        return Err("Finish this sign-in on the computer that runs the App.".into());
    };
    let pasted = pasted.trim();
    let pasted = if pasted.contains("://") {
        reqwest::Url::parse(pasted)
    } else {
        reqwest::Url::parse(&format!("http://{pasted}"))
    };
    let pasted = pasted
        .ok()
        .filter(|pasted| {
            pasted.scheme() == back.scheme()
                && pasted.host_str() == back.host_str()
                && pasted.port() == back.port()
                && pasted.path() == back.path()
                && pasted.username().is_empty()
                && pasted.password().is_none()
        })
        .ok_or("Paste the whole address your browser shows after you sign in.")?;
    if one_value(&pasted, "state") != Some(state) {
        return Err(OTHER_SIGN_IN.into());
    }
    if one_value(&pasted, "code").is_none() && one_value(&pasted, "error").is_none() {
        return Err("Paste the whole address your browser shows after you sign in.".into());
    }
    back.set_query(pasted.query());
    let answer = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|_| "RMA couldn't reach the App.")?
        .get(back)
        .send()
        .await;
    match answer {
        Err(error) if error.is_connect() => {
            Err("The App doesn't wait for this sign-in any more. Start again.".into())
        }
        Ok(answer) if answer.status().is_client_error() || answer.status().is_server_error() => {
            Err("The App didn't take this address. Start again.".into())
        }
        // It got there. How the sign-in ends is the App's to say.
        _ => Ok(()),
    }
}

#[derive(Default)]
struct DevicePrompt {
    saw_url: bool,
    next_is_code: bool,
}

impl DevicePrompt {
    fn line(&mut self, line: &str) -> Option<String> {
        const DEVICE_URL: &str = "https://auth.openai.com/codex/device";
        let line = line.trim();
        if !self.saw_url && line == DEVICE_URL {
            self.saw_url = true;
            return Some(DEVICE_URL.into());
        }
        if self.saw_url && line.starts_with("2. Enter this one-time code") {
            self.next_is_code = true;
            return None;
        }
        if std::mem::take(&mut self.next_is_code)
            && (6..=16).contains(&line.len())
            && line
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'-')
            && line
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_alphanumeric)
        {
            return Some(line.into());
        }
        None
    }
}

fn codex_browser_prompt(line: &str) -> Option<String> {
    let line = line.trim();
    let url = reqwest::Url::parse(line).ok()?;
    if url.scheme() != "https"
        || url.host_str() != Some("auth.openai.com")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || url.path() != "/oauth/authorize"
        || url.fragment().is_some()
    {
        return None;
    }
    let mut code_flow = false;
    let mut loopback_callback = false;
    for (key, value) in url.query_pairs() {
        match key.as_ref() {
            "response_type" => {
                if code_flow || value != "code" {
                    return None;
                }
                code_flow = true;
            }
            "redirect_uri" => {
                if loopback_callback {
                    return None;
                }
                loopback_callback = reqwest::Url::parse(&value).is_ok_and(|callback| {
                    callback.scheme() == "http"
                        && matches!(
                            callback.host_str(),
                            Some("127.0.0.1" | "localhost" | "[::1]")
                        )
                        && callback.port().is_some()
                        && callback.path() == "/auth/callback"
                        && callback.username().is_empty()
                        && callback.password().is_none()
                        && callback.query().is_none()
                        && callback.fragment().is_none()
                });
                if !loopback_callback {
                    return None;
                }
            }
            "code" | "access_token" | "refresh_token" | "id_token" | "code_verifier" => {
                return None;
            }
            _ => {}
        }
    }
    (code_flow && loopback_callback).then(|| url.into())
}

/// Codex owns the callback, exchange and native credential store. A named
/// account passes a staging home; the machine sign-in leaves the CLI home
/// alone. Only the public user prompt is relayed, never raw diagnostics.
pub fn spawn_codex_login(
    resolution: &Resolution,
    home: Option<&Path>,
    method: CodexSignInMethod,
    run_id: Option<&str>,
) -> Result<(std::sync::Arc<SignInRun>, tokio::process::Child), String> {
    if method == CodexSignInMethod::ChatgptPlan {
        return Err("Use a named App account to connect a ChatGPT plan.".into());
    }
    let mut command = match resolution {
        Resolution::Executable(path) => openremote_harness::paths::app_command(path),
        Resolution::NodeScript { node, script } => {
            let mut command = openremote_harness::paths::app_command(node);
            command.arg(script);
            command
        }
        Resolution::Unavailable => return Err("Codex is not installed on this machine.".into()),
    };
    command
        .args(method.args())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    let server = method == CodexSignInMethod::BrowserOauth;
    if server {
        // It talks over stdin, and its log is nobody's to read.
        command
            .stdin(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null());
    }
    if let Some(home) = home {
        openremote_codex::configure_managed_account(&mut command, home);
    }
    #[cfg(windows)]
    command.creation_flags(openremote_harness::creation_flags());
    let mut child = command
        .spawn()
        .map_err(|_| "Codex could not start its sign-in command.".to_string())?;
    let stdout = child.stdout.take().expect("stdout piped");
    let stderr = child.stderr.take();
    let run = std::sync::Arc::new(SignInRun {
        state: std::sync::Mutex::new(SignInView {
            running: true,
            method: Some(method),
            run_id: run_id.map(str::to_string),
            ..Default::default()
        }),
        stdin: tokio::sync::mpsc::channel(1).0,
        stop: tokio::sync::Notify::new(),
        device_fallback: tokio::sync::Notify::new(),
        codex_finished: Finished::default(),
        takes: Takes::Line,
    });
    if server {
        let stdin = child.stdin.take().expect("stdin piped");
        let relay = run.clone();
        tokio::spawn(async move {
            let signed_in = codex_server_sign_in(&relay, stdin, stdout).await;
            let finished = &relay.codex_finished;
            finished.signed_in.store(signed_in, Ordering::SeqCst);
            finished.settled.notify_one();
        });
        return Ok((run, child));
    }
    let stderr = stderr.expect("stderr piped");
    // Native CLI builds can print the challenge to stdout and the browser
    // URL to stderr. Drain both while retaining only method-specific prompts.
    let pipes: Vec<Box<dyn tokio::io::AsyncRead + Send + Unpin>> =
        vec![Box::new(stdout), Box::new(stderr)];
    for pipe in pipes {
        let reader = run.clone();
        tokio::spawn(async move {
            use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _};
            let mut lines = tokio::io::BufReader::new(pipe.take(16 * 1024)).lines();
            let mut device = DevicePrompt::default();
            while let Ok(Some(line)) = lines.next_line().await {
                let line = strip_ansi(&line);
                let prompt = match method {
                    CodexSignInMethod::DeviceCode => {
                        // Newer CLI versions can fall back to a loopback browser
                        // login. End that attempt without surfacing its URL.
                        if line.trim()
                            == "Device code login is not enabled; falling back to browser login."
                            || codex_browser_prompt(&line).is_some()
                        {
                            reader.device_fallback.notify_one();
                        }
                        device.line(&line)
                    }
                    CodexSignInMethod::BrowserOauth | CodexSignInMethod::ChatgptPlan => None,
                };
                if let Some(prompt) = prompt {
                    let mut state = reader.state.lock().expect("signin state lock");
                    let limit = if method == CodexSignInMethod::DeviceCode {
                        2
                    } else {
                        1
                    };
                    if state.running && state.lines.len() < limit && !state.lines.contains(&prompt)
                    {
                        state.lines.push(prompt);
                    }
                }
            }
        });
    }
    Ok((run, child))
}

/// Asks Codex's server for its sign-in page and waits for the outcome. The
/// server holds the callback, so its stdin stays open until then.
async fn codex_server_sign_in(
    run: &SignInRun,
    mut stdin: tokio::process::ChildStdin,
    stdout: tokio::process::ChildStdout,
) -> bool {
    use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _};
    const START: u64 = 2;
    let frames = [
        serde_json::json!({"id": 1, "method": "initialize", "params": {
            "clientInfo": {"name": "openremote", "version": env!("CARGO_PKG_VERSION")},
            "capabilities": {"experimentalApi": true}
        }}),
        serde_json::json!({"method": "initialized", "params": {}}),
        serde_json::json!({"id": START, "method": "account/login/start", "params": {"type": "chatgpt"}}),
    ];
    for frame in frames {
        if stdin
            .write_all(format!("{frame}\n").as_bytes())
            .await
            .is_err()
        {
            return false;
        }
    }
    if stdin.flush().await.is_err() {
        return false;
    }
    let mut lines = tokio::io::BufReader::new(stdout.take(4 * 1024 * 1024)).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let Ok(frame) = serde_json::from_str::<serde_json::Value>(&line) else {
            continue;
        };
        if frame["method"] == "account/login/completed" {
            return frame["params"]["success"] == true;
        }
        if frame["id"] == START {
            let Some(page) = frame["result"]["authUrl"]
                .as_str()
                .and_then(codex_browser_prompt)
            else {
                return false;
            };
            let mut state = run.state.lock().expect("signin state lock");
            if state.running {
                state.lines = vec![page];
            }
        }
    }
    false
}

/// Names the file a caught sign-in page is written to. A login started with
/// it has this program as its `BROWSER`.
pub const PAGE_FILE_ENV: &str = "OPENREMOTE_SIGN_IN_PAGE";

/// How long a printed link waits for the page the App is about to open.
const PAGE_WAIT: Duration = Duration::from_millis(1500);

/// This program, run in a browser's place: keeps the page and opens nothing.
pub fn catch_page(file: &Path, args: &[String]) -> bool {
    let Some(page) = args.iter().find_map(|arg| sign_in_page(arg)) else {
        return false;
    };
    // Renamed into place, so the reader never sees half an address.
    let partial = file.with_extension("partial");
    write_private(&partial, page.as_bytes()).is_ok() && std::fs::rename(&partial, file).is_ok()
}

fn sign_in_page(text: &str) -> Option<String> {
    let url = reqwest::Url::parse(text.trim().trim_matches('"')).ok()?;
    (url.scheme() == "https" && url.username().is_empty() && url.password().is_none())
        .then(|| url.into())
}

/// A private folder for one login's caught page, removed with it.
struct PageCatcher {
    dir: PathBuf,
}

impl PageCatcher {
    /// Points the login's browser at this program. Without a folder or a
    /// path to itself the login still runs, and prints its link.
    fn install(command: &mut tokio::process::Command) -> Option<Self> {
        let program = std::env::current_exe().ok()?;
        let dir = std::env::temp_dir().join(format!("rma-sign-in-{}", uuid::Uuid::new_v4()));
        create_private_dir(&dir).ok()?;
        let catcher = Self { dir };
        command
            .env("BROWSER", program)
            .env(PAGE_FILE_ENV, catcher.file());
        Some(catcher)
    }

    fn file(&self) -> PathBuf {
        self.dir.join("page")
    }

    async fn watch(self, run: std::sync::Arc<SignInRun>) {
        loop {
            let page = std::fs::read_to_string(self.file())
                .ok()
                .and_then(|text| sign_in_page(&text));
            {
                let mut state = run.state.lock().expect("signin state lock");
                if state.closed {
                    return;
                }
                if page.is_some() || !state.running {
                    state.page = page;
                    return;
                }
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}

impl Drop for PageCatcher {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Spawn the harness's own login command with piped stdio. The returned
/// run relays its words; the caller keeps the child's reaper - exit
/// status lands through `on_exit`, after which the registry is re-probed.
pub async fn spawn_login(
    harness_id: &str,
    resolution: &Resolution,
) -> Result<(std::sync::Arc<SignInRun>, tokio::process::Child), String> {
    let Some(argv) = login_argv(harness_id) else {
        return Err(format!(
            "'{harness_id}' signs in through its own setup - no login command to relay"
        ));
    };
    let (program, mut full): (std::path::PathBuf, Vec<std::ffi::OsString>) = match resolution {
        Resolution::Executable(path) => (path.clone(), Vec::new()),
        Resolution::NodeScript { node, script } => {
            (node.clone(), vec![script.as_os_str().to_os_string()])
        }
        Resolution::Unavailable => {
            return Err(format!("'{harness_id}' is not installed on this machine"));
        }
    };
    full.extend(argv.iter().map(|arg| (*arg).into()));

    let mut command = openremote_harness::paths::app_command(&program);
    command.args(&full);
    let catcher = PageCatcher::install(&mut command);
    // Only Claude Code prints a second link, one that needs a pasted code.
    let page_wait = (catcher.is_some() && harness_id == "claude").then_some(PAGE_WAIT);
    let takes = if harness_id == "opencode" {
        Takes::AppAddress
    } else {
        Takes::Line
    };
    let (run, child) = spawn_piped_command(command, page_wait, false, takes)?;
    if let Some(catcher) = catcher {
        tokio::spawn(catcher.watch(run.clone()));
    }
    Ok((run, child))
}

/// Runs an App's own login command on one added account. `command` is made
/// like the account's chats (`Program::command`), so it can only write the
/// login where they read it. `returns_here` is what
/// `AccountApp::returns_here` says.
pub fn spawn_account_login(
    name: &str,
    mut command: tokio::process::Command,
    opens_own_page: bool,
    pastes_code: bool,
    returns_here: bool,
) -> Result<(std::sync::Arc<SignInRun>, tokio::process::Child), String> {
    let catcher = (!opens_own_page)
        .then(|| PageCatcher::install(&mut command))
        .flatten();
    // The page caught returns by itself, so it is the better one to show.
    let page_wait = (catcher.is_some() && pastes_code).then_some(PAGE_WAIT);
    let takes = if returns_here {
        Takes::AppAddress
    } else {
        Takes::Line
    };
    let (run, child) = spawn_piped_command(command, page_wait, true, takes)
        .map_err(|_| format!("{name} could not start its sign-in command."))?;
    if let Some(catcher) = catcher {
        tokio::spawn(catcher.watch(run.clone()));
    }
    Ok((run, child))
}

/// Spawn Freehand's `login --no-browser` command (native or WSL2).
pub fn spawn_freehand_login(
    target: &crate::freehand::FreehandTarget,
) -> Result<(std::sync::Arc<SignInRun>, tokio::process::Child), String> {
    let command = crate::freehand::login_command(target)?;
    spawn_piped_command(command, None, false, Takes::AppAddress)
}

/// Whether a line has an email address in it, such as "Signed in as ...".
fn names_someone(line: &str) -> bool {
    line.split_whitespace()
        .filter(|word| !word.contains("://"))
        .any(|word| {
            word.split_once('@')
                .is_some_and(|(name, host)| !name.is_empty() && host.contains('.'))
        })
}

/// `unnamed` leaves out what names the person: other devices can read how an
/// account's sign-in goes.
fn spawn_piped_command(
    mut command: tokio::process::Command,
    page_wait: Option<Duration>,
    unnamed: bool,
    takes: Takes,
) -> Result<(std::sync::Arc<SignInRun>, tokio::process::Child), String> {
    command
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    // Windows: no console flash, no Ctrl-C from a shared console; the
    // why lives on openremote_harness::creation_flags.
    #[cfg(windows)]
    command.creation_flags(openremote_harness::creation_flags());
    let mut child = command.spawn().map_err(|e| format!("spawn failed: {e}"))?;

    let stdout = child.stdout.take().expect("stdout piped");
    let stderr = child.stderr.take().expect("stderr piped");
    let (stdin_tx, mut stdin_rx) = tokio::sync::mpsc::channel::<String>(4);
    let run = std::sync::Arc::new(SignInRun {
        state: std::sync::Mutex::new(SignInView {
            running: true,
            pastes_address: !matches!(takes, Takes::Line),
            ..Default::default()
        }),
        stdin: stdin_tx,
        stop: tokio::sync::Notify::new(),
        device_fallback: tokio::sync::Notify::new(),
        codex_finished: Finished::default(),
        takes,
    });

    // The CLI's own words, line by line, from both pipes. ANSI escapes
    // are stripped - the console renders the words, not the terminal
    // dressing the CLI assumed it had.
    let readers: Vec<Box<dyn tokio::io::AsyncRead + Send + Unpin>> =
        vec![Box::new(stdout), Box::new(stderr)];
    for pipe in readers {
        let run = std::sync::Arc::clone(&run);
        tokio::spawn(async move {
            use tokio::io::AsyncBufReadExt;
            let mut lines = tokio::io::BufReader::new(pipe).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let clean = strip_ansi(&line);
                if clean.trim().is_empty() || (unnamed && names_someone(&clean)) {
                    continue;
                }
                let mut state = run.state.lock().expect("signin state lock");
                // The transcript is bounded - a login that chatters
                // cannot grow the daemon's memory. An account's ends with
                // its run, and the pipe is still read to its end.
                if !state.closed && state.lines.len() < 200 {
                    if state.page_due.is_none() && clean.contains("https://") {
                        state.page_due = page_wait.map(|wait| Instant::now() + wait);
                    }
                    state.lines.push(clean);
                }
            }
        });
    }

    // The human's answers ride back through stdin until the CLI closes.
    let mut stdin = child.stdin.take().expect("stdin piped");
    let writer = tokio::spawn(async move {
        use tokio::io::AsyncWriteExt;
        while let Some(line) = stdin_rx.recv().await {
            if stdin.write_all(line.as_bytes()).await.is_err() {
                break;
            }
            let _ = stdin.flush().await;
        }
        // Dropping closes the pipe - a CLI that reads stdin to the end
        // (an abandoned prompt) sees EOF, not a hang.
        stdin_rx.close();
    });

    // The writer rides with the child: when the reaper kills a timed-out
    // child, the writer's stdin handle drops too.
    std::mem::forget(writer);

    Ok((run, child))
}

#[derive(Clone, Debug)]
struct PiOAuthCallback {
    code: String,
    state: Option<String>,
    client_id: Option<String>,
}

/// The ID token an added account's sign-in got, and what it must match.
struct PiIdToken {
    jwt: String,
    client_id: String,
    nonce: String,
    access: String,
}

/// The issuer and the subject of an ID token that is what it should be.
type Verified = Pin<Box<dyn Future<Output = Result<(String, String), String>> + Send>>;
type PiVerify = Box<dyn FnOnce(PiIdToken) -> Verified + Send>;

fn verify_pi_id_token(token: PiIdToken) -> Verified {
    Box::pin(async move {
        crate::siwc::verified_subject(&token.jwt, &token.client_id, &token.nonce, &token.access)
            .await
            .map_err(|_| "Couldn't verify who signed in with ChatGPT. Try again.".to_string())
    })
}

struct PiLogin<'a> {
    authorize_base: &'a str,
    token_url: &'a str,
    bind_addr: SocketAddr,
    agent_dir: PathBuf,
    timeout: Duration,
    /// Set for an added account, which must know whose login it is.
    verify: Option<PiVerify>,
}

/// Start Pi Agent's native ChatGPT OAuth PKCE flow (`openai-chatgpt`),
/// writing credentials cleanly into `~/.pi/agent/auth.json`.
pub async fn spawn_pi_chatgpt_login<F, Fut>(
    on_settled: F,
) -> Result<std::sync::Arc<SignInRun>, String>
where
    F: FnOnce() -> Fut + Send + 'static,
    Fut: Future<Output = ()> + Send + 'static,
{
    let agent_dir = openremote_pi::config::agent_dir()
        .ok_or_else(|| "could not determine Pi Agent config directory".to_string())?;
    spawn_pi_chatgpt_login_with(
        PI_AUTHORIZE_URL,
        PI_TOKEN_URL,
        PI_CALLBACK_ADDR.parse().expect("valid callback addr"),
        agent_dir,
        TIMEOUT,
        on_settled,
    )
    .await
}

async fn spawn_pi_chatgpt_login_with<F, Fut>(
    authorize_base: &str,
    token_url: &str,
    bind_addr: SocketAddr,
    agent_dir: PathBuf,
    timeout_dur: Duration,
    on_settled: F,
) -> Result<std::sync::Arc<SignInRun>, String>
where
    F: FnOnce() -> Fut + Send + 'static,
    Fut: Future<Output = ()> + Send + 'static,
{
    pi_chatgpt_login(
        PiLogin {
            authorize_base,
            token_url,
            bind_addr,
            agent_dir,
            timeout: timeout_dur,
            verify: None,
        },
        move |run, result| {
            let ok = result.is_ok();
            {
                let mut s = run.state.lock().expect("signin state lock");
                s.running = false;
                s.done = Some(match result {
                    Ok(()) => SignInDone {
                        ok: true,
                        text: "Signed in to Pi Agent with ChatGPT.".to_string(),
                    },
                    Err(text) => SignInDone { ok: false, text },
                });
            }
            async move {
                if ok {
                    on_settled().await;
                }
            }
        },
    )
}

/// The same sign-in for one added account. It writes to `home`, and `finish`
/// decides what becomes of it.
pub fn spawn_pi_account_login(
    home: PathBuf,
    finish: impl FnOnce(Result<(), String>) -> Result<(), String> + Send + 'static,
) -> Result<std::sync::Arc<SignInRun>, String> {
    pi_account_login(
        PiLogin {
            authorize_base: PI_AUTHORIZE_URL,
            token_url: PI_TOKEN_URL,
            bind_addr: PI_CALLBACK_ADDR.parse().expect("valid callback addr"),
            agent_dir: home,
            timeout: TIMEOUT,
            verify: Some(Box::new(verify_pi_id_token)),
        },
        finish,
    )
}

fn pi_account_login(
    login: PiLogin<'_>,
    finish: impl FnOnce(Result<(), String>) -> Result<(), String> + Send + 'static,
) -> Result<std::sync::Arc<SignInRun>, String> {
    pi_chatgpt_login(login, move |run, result| {
        let result = result.map_err(|error| match error.as_str() {
            "stopped" => "Sign-in cancelled.".into(),
            _ => error,
        });
        run.finish_account("Pi Agent", finish(result));
        std::future::ready(())
    })
}

fn pi_chatgpt_login<F, Fut>(
    login: PiLogin<'_>,
    settle: F,
) -> Result<std::sync::Arc<SignInRun>, String>
where
    F: FnOnce(std::sync::Arc<SignInRun>, Result<(), String>) -> Fut + Send + 'static,
    Fut: Future<Output = ()> + Send + 'static,
{
    let PiLogin {
        authorize_base,
        token_url,
        bind_addr,
        agent_dir,
        timeout,
        verify,
    } = login;
    let account = verify.is_some();
    // It names this installation, whoever signs in, so an account takes the
    // person's own and leaves its folder without settings.
    let device_id = if account {
        openremote_pi::config::agent_dir()
            .and_then(|own| pi_device_id(&own))
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string())
    } else {
        ensure_pi_device_id(&agent_dir)
    };
    let verifier = random_base64url(32)?;
    let state_token = random_base64url(16)?;
    let nonce = random_base64url(16)?;
    let challenge = {
        let digest = Sha256::digest(verifier.as_bytes());
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(digest)
    };

    // Bind loopback callback server before building redirect_uri so test runs
    // on port 0 get their actual ephemeral port. In production on port 1455,
    // if another process holds 1455, keep going using the redirect-URL paste fallback.
    let (listener, redirect_uri, port_busy_note) = match listen(bind_addr) {
        Ok(l) => {
            let port = l
                .local_addr()
                .map(|a| a.port())
                .unwrap_or_else(|_| bind_addr.port());
            (Some(l), format!("http://127.0.0.1:{port}{PI_CALLBACK_PATH}"), None)
        }
        Err(_) => (
            None,
            format!("http://127.0.0.1:1455{PI_CALLBACK_PATH}"),
            Some("Local callback port 1455 is busy; after signing in, paste the final redirect URL below.".to_string()),
        ),
    };

    let auth_url = build_authorize_url(
        authorize_base,
        &redirect_uri,
        &device_id,
        &state_token,
        &challenge,
        &nonce,
    );

    let mut initial_lines = vec![
        "Sign in with ChatGPT to authorize Pi Agent.".to_string(),
        auth_url,
    ];
    if let Some(note) = port_busy_note {
        initial_lines.push(note);
    } else {
        initial_lines.push(
            "If the automatic return does not complete, paste the final redirect URL below."
                .to_string(),
        );
    }

    let (stdin_tx, mut stdin_rx) = tokio::sync::mpsc::channel::<String>(4);
    let run = std::sync::Arc::new(SignInRun {
        state: std::sync::Mutex::new(SignInView {
            running: true,
            lines: initial_lines,
            pastes_address: true,
            ..Default::default()
        }),
        stdin: stdin_tx,
        stop: tokio::sync::Notify::new(),
        device_fallback: tokio::sync::Notify::new(),
        codex_finished: Finished::default(),
        takes: Takes::PiAddress {
            state: state_token.clone(),
            whole: account,
        },
    });

    let (cb_tx, mut cb_rx) = tokio::sync::mpsc::channel::<Result<PiOAuthCallback, String>>(2);
    let callback_server = listener.map(|tcp| {
        let cb_tx = cb_tx.clone();
        let router = axum::Router::new().route(
            PI_CALLBACK_PATH,
            axum::routing::get(move |axum::extract::RawQuery(raw): axum::extract::RawQuery| {
                let cb_tx = cb_tx.clone();
                async move {
                    let params = parse_query_pairs(raw.as_deref().unwrap_or(""));
                    if let Some(err) = params.get("error") {
                        let desc = params
                            .get("error_description")
                            .map(String::as_str)
                            .unwrap_or("Authorization failed");
                        let _ = cb_tx.send(Err(format!("{err}: {desc}"))).await;
                        return axum::response::Html(
                            "<html><body><h2>Sign-in failed</h2><p>You can close this tab and return to RMA.</p></body></html>",
                        );
                    }
                    let Some(code) = params.get("code").cloned().filter(|s| !s.is_empty()) else {
                        return axum::response::Html(
                            "<html><body><h2>Missing code</h2><p>Close this tab and try again.</p></body></html>",
                        );
                    };
                    let state = params.get("state").cloned();
                    let client_id = params.get("client_id").cloned();
                    let _ = cb_tx
                        .send(Ok(PiOAuthCallback {
                            code,
                            state,
                            client_id,
                        }))
                        .await;
                    axum::response::Html(
                        "<html><body><h2>Signed in to Pi Agent with ChatGPT</h2><p>You can close this tab and return to RMA.</p></body></html>",
                    )
                }
            }),
        );
        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        tokio::spawn(async move {
            let _ = axum::serve(tcp, router)
                .with_graceful_shutdown(async move {
                    let _ = shutdown_rx.await;
                })
                .await;
        });
        shutdown_tx
    });

    let run_task = std::sync::Arc::clone(&run);
    let token_url = token_url.to_string();
    tokio::spawn(async move {
        let deadline = tokio::time::sleep(timeout);
        tokio::pin!(deadline);

        let result: Result<(), String> = 'wait: loop {
            // A code to exchange. A stop or the deadline ends that too, so a
            // sign-in given up at the last moment saves nothing.
            let (code, issued_client) = tokio::select! {
                biased;
                _ = run_task.stopped() => {
                    break 'wait Err("stopped".to_string());
                }
                _ = &mut deadline => {
                    break 'wait Err("login timed out after ten minutes".to_string());
                }
                // Without a server of its own nothing ever arrives here, and
                // the pasted line below must still get its turn.
                Some(returned) = cb_rx.recv() => {
                    match returned {
                        Ok(cb) => {
                            if cb.state.as_deref() != Some(state_token.as_str()) {
                                let mut s = run_task.state.lock().expect("signin state lock");
                                if s.lines.len() < 200 {
                                    s.lines.push("Ignored callback with mismatched state.".to_string());
                                }
                                continue;
                            }
                            (cb.code, cb.client_id)
                        }
                        Err(err) => break 'wait Err(err),
                    }
                }
                Some(line) = stdin_rx.recv() => {
                    match pi_return(&line, &state_token, account) {
                        Ok(cb) => (cb.code, cb.client_id),
                        Err(msg) => {
                            let mut s = run_task.state.lock().expect("signin state lock");
                            if s.lines.len() < 200 {
                                s.lines.push(msg);
                            }
                            continue;
                        }
                    }
                }
            };
            let client_id = match issued_client {
                Some(id) if !account || crate::siwc::valid_client_id(&id) => id,
                None if !account => PI_DYNAMIC_CLIENT_ID.to_string(),
                _ => {
                    break 'wait Err(
                        "ChatGPT did not register Pi Agent for this account. Try again.".into(),
                    );
                }
            };
            let login = async {
                let (entry, id_token) =
                    exchange_pi_token(&token_url, &code, &verifier, &redirect_uri, &client_id)
                        .await?;
                let Some(verify) = verify else {
                    return Ok::<_, String>((entry, None));
                };
                let identity = pi_identity(&entry, id_token, client_id, nonce, verify).await?;
                Ok((entry, Some(identity)))
            };
            let result = tokio::select! {
                biased;
                _ = run_task.stopped() => Err("stopped".to_string()),
                _ = &mut deadline => Err("login timed out after ten minutes".to_string()),
                login = login => login,
            };
            break 'wait result.and_then(|(entry, identity)| {
                if let Some(identity) = identity {
                    write_private(
                        &agent_dir.join(PI_IDENTITY_FILE),
                        identity.to_string().as_bytes(),
                    )
                    .map_err(|_| "Couldn't save the Pi Agent sign-in.".to_string())?;
                }
                save_pi_openai_auth(&agent_dir, entry)
            });
        };

        if let Some(tx) = callback_server {
            let _ = tx.send(());
        }

        settle(run_task, result).await;
    });

    Ok(run)
}

fn listen(addr: SocketAddr) -> std::io::Result<tokio::net::TcpListener> {
    let listener = std::net::TcpListener::bind(addr)?;
    listener.set_nonblocking(true)?;
    tokio::net::TcpListener::from_std(listener)
}

fn random_base64url(len: usize) -> Result<String, String> {
    use ring::rand::{SecureRandom as _, SystemRandom};
    let rng = SystemRandom::new();
    let mut buf = vec![0u8; len];
    rng.fill(&mut buf)
        .map_err(|_| "system RNG failed while generating OAuth state".to_string())?;
    Ok(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(buf))
}

fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 16);
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(byte as char);
            }
            _ => {
                use std::fmt::Write as _;
                let _ = write!(out, "%{byte:02X}");
            }
        }
    }
    out
}

fn percent_decode(input: &str) -> String {
    let mut bytes = Vec::with_capacity(input.len());
    let raw = input.as_bytes();
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'%' && i + 2 < raw.len() {
            let decoded = std::str::from_utf8(&raw[i + 1..i + 3])
                .ok()
                .and_then(|hex| u8::from_str_radix(hex, 16).ok());
            if let Some(value) = decoded {
                bytes.push(value);
                i += 3;
                continue;
            }
        }
        if raw[i] == b'+' {
            bytes.push(b' ');
        } else {
            bytes.push(raw[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn parse_query_pairs(query: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for part in query.trim_start_matches('?').split('&') {
        if part.is_empty() {
            continue;
        }
        if let Some((k, v)) = part.split_once('=') {
            map.insert(percent_decode(k), percent_decode(v));
        } else {
            map.insert(percent_decode(part), String::new());
        }
    }
    map
}

fn build_authorize_url(
    base: &str,
    redirect_uri: &str,
    device_id: &str,
    state: &str,
    challenge: &str,
    nonce: &str,
) -> String {
    let host_id = format!("urn:uuid:{device_id}");
    let pairs = [
        ("client_id", PI_DYNAMIC_CLIENT_ID),
        ("agent_name_hint", PI_AGENT_NAME_HINT),
        ("ext_agent_host_id", host_id.as_str()),
        ("response_type", "code"),
        ("redirect_uri", redirect_uri),
        ("resource", PI_RESOURCE),
        ("scope", PI_SCOPE),
        ("state", state),
        ("code_challenge", challenge),
        ("code_challenge_method", "S256"),
        ("nonce", nonce),
    ];
    let qs = pairs
        .iter()
        .map(|(k, v)| format!("{}={}", percent_encode(k), percent_encode(v)))
        .collect::<Vec<_>>()
        .join("&");
    let sep = if base.contains('?') { '&' } else { '?' };
    format!("{base}{sep}{qs}")
}

/// What a pasted address of Pi's page brings back, when it is of the sign-in
/// with this state. `whole` refuses a code that comes without one.
fn pi_return(line: &str, state: &str, whole: bool) -> Result<PiOAuthCallback, String> {
    let returned = parse_redirect_input(line)?;
    match returned.state.as_deref() {
        Some(given) if given == state => Ok(returned),
        None if !whole => Ok(returned),
        None => Err("Paste the whole address your browser shows after you sign in.".into()),
        Some(_) => Err(OTHER_SIGN_IN.into()),
    }
}

fn parse_redirect_input(input: &str) -> Result<PiOAuthCallback, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("Paste the redirect URL returned by your browser.".to_string());
    }
    let query = trimmed
        .split_once('#')
        .map(|(before, _)| before)
        .unwrap_or(trimmed);
    let query = query.split_once('?').map(|(_, q)| q).unwrap_or(query);
    let params = parse_query_pairs(query);
    if let Some(err) = params.get("error") {
        let desc = params
            .get("error_description")
            .map(String::as_str)
            .unwrap_or("Authorization failed");
        return Err(format!("{err}: {desc}"));
    }
    let code = params
        .get("code")
        .cloned()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            "Could not find an authorization code in the pasted URL. Paste the full redirect URL."
                .to_string()
        })?;
    Ok(PiOAuthCallback {
        code,
        state: params.get("state").cloned(),
        client_id: params.get("client_id").cloned(),
    })
}

/// Checks an added account's new login, and says whose it is.
async fn pi_identity(
    entry: &serde_json::Value,
    id_token: Option<String>,
    client_id: String,
    nonce: String,
    verify: PiVerify,
) -> Result<serde_json::Value, String> {
    let direct = serde_json::Value::from(crate::siwc::DIRECT_SCOPE);
    if !entry["scopes"]
        .as_array()
        .is_some_and(|scopes| scopes.contains(&direct))
    {
        return Err(
            "ChatGPT didn't let Pi Agent use this plan. Sign in again and allow it.".into(),
        );
    }
    let token = PiIdToken {
        jwt: id_token.ok_or("ChatGPT didn't say who signed in. Try again.")?,
        client_id: client_id.clone(),
        nonce,
        access: entry["access"].as_str().unwrap_or_default().to_owned(),
    };
    let (iss, sub) = verify(token).await?;
    Ok(serde_json::json!({ "iss": iss, "sub": sub, "clientId": client_id }))
}

fn pi_device_id(agent_dir: &Path) -> Option<String> {
    let bytes = std::fs::read(agent_dir.join("settings.json")).ok()?;
    let settings: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let id = settings["deviceId"].as_str()?.trim();
    (!id.is_empty()).then(|| id.to_owned())
}

fn ensure_pi_device_id(agent_dir: &Path) -> String {
    if let Some(known) = pi_device_id(agent_dir) {
        return known;
    }
    let settings_path = agent_dir.join("settings.json");
    if let Ok(bytes) = std::fs::read(&settings_path) {
        if let Ok(mut doc) = serde_json::from_slice::<serde_json::Value>(&bytes) {
            let generated = uuid::Uuid::new_v4().to_string();
            if let Some(obj) = doc.as_object_mut() {
                obj.insert(
                    "deviceId".into(),
                    serde_json::Value::String(generated.clone()),
                );
                if let Ok(serialized) = serde_json::to_vec_pretty(&doc) {
                    let _ = write_private(&settings_path, &serialized);
                }
            }
            return generated;
        }
        return uuid::Uuid::new_v4().to_string();
    }

    let generated = uuid::Uuid::new_v4().to_string();
    let doc = serde_json::json!({ "deviceId": generated });
    if let Ok(serialized) = serde_json::to_vec_pretty(&doc) {
        let _ = write_private(&settings_path, &serialized);
    }
    generated
}

async fn exchange_pi_token(
    token_url: &str,
    code: &str,
    verifier: &str,
    redirect_uri: &str,
    client_id: &str,
) -> Result<(serde_json::Value, Option<String>), String> {
    let body = [
        ("grant_type", "authorization_code"),
        ("client_id", client_id),
        ("code", code),
        ("code_verifier", verifier),
        ("redirect_uri", redirect_uri),
        ("resource", PI_RESOURCE),
    ]
    .iter()
    .map(|(k, v)| format!("{}={}", percent_encode(k), percent_encode(v)))
    .collect::<Vec<_>>()
    .join("&");

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| format!("failed to build HTTP client: {e}"))?;
    let resp = client
        .post(token_url)
        .header("content-type", "application/x-www-form-urlencoded")
        .body(body)
        .send()
        .await
        .map_err(|e| format!("ChatGPT token request failed: {e}"))?;

    let status = resp.status();
    let payload: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| format!("invalid token response from ChatGPT (HTTP {status}): {e}"))?;
    if !status.is_success() {
        let detail = payload
            .get("error_description")
            .or_else(|| payload.get("error"))
            .and_then(|v| v.as_str())
            .unwrap_or("token exchange failed");
        return Err(format!(
            "ChatGPT token exchange failed ({status}): {detail}"
        ));
    }
    let access = payload
        .get("access_token")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "ChatGPT response missing access_token".to_string())?;
    let refresh = payload
        .get("refresh_token")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "ChatGPT response missing refresh_token".to_string())?;
    let expires_in = payload
        .get("expires_in")
        .and_then(|v| v.as_i64())
        .unwrap_or(3600);
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let expires = now_ms + expires_in * 1000 - 180_000;
    let scopes: Vec<String> = payload
        .get("scope")
        .and_then(|v| v.as_str())
        .map(|s| s.split_whitespace().map(String::from).collect())
        .unwrap_or_else(|| PI_SCOPE.split_whitespace().map(String::from).collect());

    let id_token = payload["id_token"].as_str().map(str::to_owned);
    let entry = serde_json::json!({
        "type": "oauth",
        "access": access,
        "refresh": refresh,
        "expires": expires,
        "clientId": client_id,
        "scopes": scopes,
    });
    Ok((entry, id_token))
}

fn save_pi_openai_auth(agent_dir: &Path, entry: serde_json::Value) -> Result<(), String> {
    let auth_path = agent_dir.join("auth.json");
    let mut doc = match std::fs::read(&auth_path) {
        Ok(bytes) => serde_json::from_slice::<serde_json::Value>(&bytes).map_err(|e| {
            format!(
                "existing Pi auth.json at {} is invalid JSON: {e}",
                auth_path.display()
            )
        })?,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => serde_json::json!({}),
        Err(err) => return Err(format!("could not read {}: {err}", auth_path.display())),
    };
    let Some(obj) = doc.as_object_mut() else {
        return Err(format!(
            "Pi auth.json at {} must be a JSON object",
            auth_path.display()
        ));
    };
    obj.insert("openai".to_string(), entry);
    let bytes = serde_json::to_vec_pretty(&doc)
        .map_err(|e| format!("failed to serialize Pi auth.json: {e}"))?;
    write_private(&auth_path, &bytes)
        .map_err(|e| format!("could not write {}: {e}", auth_path.display()))
}

/// Muse's own login, asked for over its protocol: the person signs in on
/// Meta's page, or pastes an API key. `finish` decides what becomes of it.
/// It answers at once, and the page follows in the view's lines.
pub fn spawn_muse_login<F, Fut>(
    resolution: Resolution,
    account: Option<openremote_harness::AccountLaunch>,
    finish: F,
) -> std::sync::Arc<SignInRun>
where
    F: FnOnce(Result<(), String>) -> Fut + Send + 'static,
    Fut: Future<Output = Result<(), String>> + Send + 'static,
{
    let (stdin, mut keys) = tokio::sync::mpsc::channel::<String>(1);
    let run = std::sync::Arc::new(SignInRun {
        state: std::sync::Mutex::new(SignInView {
            running: true,
            ..Default::default()
        }),
        stdin,
        stop: tokio::sync::Notify::new(),
        device_fallback: tokio::sync::Notify::new(),
        codex_finished: Finished::default(),
        takes: Takes::MetaKey,
    });
    let started = run.clone();
    tokio::spawn(async move {
        let show = |page: openremote_muse::Page| {
            let mut lines = vec!["Sign in with your Meta account".to_string(), page.url];
            lines.extend(
                page.code
                    .map(|code| format!("Enter this one-time code: {code}")),
            );
            let mut state = run.state.lock().expect("signin state lock");
            state.lines = lines;
            state.takes_key = true;
        };
        let result = tokio::select! {
            biased;
            _ = run.stopped() => Err("Sign-in cancelled.".to_string()),
            _ = tokio::time::sleep(TIMEOUT) => Err("Muse Code sign-in timed out. Try again.".into()),
            result = openremote_muse::sign_in(&resolution, account.as_ref(), &mut keys, show) => {
                result.map_err(String::from)
            }
        };
        let result = finish(result).await;
        run.finish_account("Muse Code", result);
    });
    started
}

/// The exit status settles the run: the CLI's own closing words (its
/// combined pipes, trimmed) become the done fact the console shows.
pub fn settle(run: &SignInRun, status: &std::process::ExitStatus) -> SignInDone {
    let done = SignInDone {
        ok: status.success(),
        text: if status.success() {
            "signed in".to_string()
        } else {
            format!("exit {}", status.code().unwrap_or(-1))
        },
    };
    run.state.lock().expect("signin state lock").done = Some(done.clone());
    run.state.lock().expect("signin state lock").running = false;
    done
}

/// Mark a run failed without an exit status (the timeout killed it).
pub fn fail(run: &SignInRun, text: &str) -> SignInDone {
    let done = SignInDone {
        ok: false,
        text: text.to_string(),
    };
    let mut state = run.state.lock().expect("signin state lock");
    state.done = Some(done.clone());
    state.running = false;
    done
}

/// Strip ANSI escape sequences and OSC commands - the words stay, the
/// terminal dressing goes.
fn strip_ansi(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            out.push(c);
            continue;
        }
        match chars.peek() {
            Some('[') => {
                chars.next();
                for c in chars.by_ref() {
                    if c.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            Some(']') => {
                chars.next();
                for c in chars.by_ref() {
                    if c == '\u{7}' || c == '\u{1b}' {
                        break;
                    }
                }
            }
            _ => {
                chars.next();
            }
        }
    }
    out
}

/// How long a login may run before the daemon gives up on it.
pub fn timeout() -> Duration {
    TIMEOUT
}

pub fn codex_timeout() -> Duration {
    Duration::from_secs(15 * 60)
}

#[cfg(test)]
mod managed_tests {
    use super::*;

    #[test]
    fn signin_device_code_relays_only_the_provider_link_and_challenge() {
        let mut prompt = DevicePrompt::default();
        assert_eq!(prompt.line("AUTH-TOKN"), None);
        assert_eq!(
            prompt.line("https://auth.openai.com/codex/device.example"),
            None
        );
        assert_eq!(
            prompt.line("   https://auth.openai.com/codex/device"),
            Some("https://auth.openai.com/codex/device".into()),
        );
        assert_eq!(
            prompt.line("2. Enter this one-time code (expires in 15 minutes)"),
            None
        );
        assert_eq!(prompt.line("   ABCD-5678"), Some("ABCD-5678".into()));
        assert_eq!(prompt.line("SECRET-123"), None);
    }

    #[test]
    fn signin_browser_prompt_accepts_only_a_provider_authorize_url_with_loopback_callback() {
        let url = "https://auth.openai.com/oauth/authorize?response_type=code&client_id=fixture&redirect_uri=http%3A%2F%2Flocalhost%3A1455%2Fauth%2Fcallback&state=fixture";
        assert_eq!(codex_browser_prompt(url).as_deref(), Some(url));
        for invalid in [
            url.replace("auth.openai.com", "auth.openai.com.example.test"),
            url.replace("https:", "http:"),
            url.replace("localhost", "example.test"),
            url.replace("auth%2Fcallback", "wrong"),
            url.replace("response_type=code", "response_type=token"),
            format!("{url}&response_type=code"),
            format!("{url}&redirect_uri=http%3A%2F%2Fexample.test"),
            format!("{url}&code_verifier=fixture"),
            format!("{url}&access_token=fixture"),
            "http://localhost:1455/auth/callback?code=fixture".into(),
        ] {
            assert_eq!(codex_browser_prompt(&invalid), None, "{invalid}");
        }
    }

    #[test]
    fn a_page_an_app_opens_is_kept_instead_of_opened() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("page");
        let page =
            "https://claude.example.test/authorize?redirect_uri=http%3A%2F%2Flocalhost%3A1&state=a";
        for refused in [
            "file:///etc/passwd",
            "http://example.test/",
            "https://me@example.test/",
            "--help",
        ] {
            assert!(!catch_page(&file, &[refused.into()]), "{refused}");
        }
        assert!(!file.exists());
        // Some shells hand the address over with its quotes.
        assert!(catch_page(&file, &[format!("\"{page}\"")]));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), page);
    }

    #[test]
    fn a_printed_link_waits_for_the_page_that_needs_no_code() {
        let run = SignInRun::chatgpt_plan("https://example.test/manual".into());
        let set = |change: &dyn Fn(&mut SignInView)| change(&mut run.state.lock().unwrap());
        set(&|view| {
            view.lines.insert(0, "Opening browser to sign in".into());
            view.page_due = Some(Instant::now() + Duration::from_secs(60));
        });
        assert_eq!(run.view().lines, ["Opening browser to sign in"]);
        set(&|view| view.page = Some("https://example.test/local".into()));
        assert_eq!(run.view().lines.len(), 2);
        set(&|view| {
            view.page = None;
            view.page_due = Some(Instant::now());
        });
        assert_eq!(
            run.view().lines.len(),
            2,
            "the printed link is the fallback"
        );
    }

    #[test]
    fn signin_browser_views_are_visible_only_locally() {
        let mut view = SignInView {
            method: Some(CodexSignInMethod::BrowserOauth),
            ..Default::default()
        };
        assert!(view.visible_to(true));
        assert!(!view.visible_to(false));
        view.method = Some(CodexSignInMethod::DeviceCode);
        assert!(view.visible_to(false));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_catalog_signs_harnesses_in_in_their_own_words() {
        assert_eq!(login_argv("claude"), Some(&["auth", "login"][..]));
        assert_eq!(login_argv("codex"), Some(&["login"][..]));
        assert_eq!(login_argv("grok"), Some(&["login"][..]));
        assert_eq!(
            login_argv("opencode"),
            Some(
                &[
                    "--standalone",
                    "auth",
                    "login",
                    "openai",
                    "--method",
                    "chatgpt-token-sharing"
                ][..]
            )
        );
        assert_eq!(login_argv("freehand"), Some(&["login", "--no-browser"][..]));
        assert!(login_supported("pi"));
        assert!(login_supported("opencode"));
        assert!(login_supported("freehand"));
        assert!(login_supported("muse"));
        // Antigravity has no login command.
        assert!(!login_supported("agy"));
    }

    #[tokio::test]
    async fn an_unavailable_harness_refuses_instead_of_running() {
        let err = spawn_login("codex", &Resolution::Unavailable)
            .await
            .err()
            .expect("refusal");
        assert!(err.contains("not installed"), "got: {err}");
    }

    #[tokio::test]
    async fn a_harness_without_a_login_command_says_so() {
        let err = spawn_login("agy", &Resolution::Unavailable)
            .await
            .err()
            .expect("refusal");
        assert!(err.contains("through its own setup"), "got: {err}");
    }

    #[tokio::test]
    async fn pi_chatgpt_oauth_completes_loopback_and_preserves_other_keys() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        std::fs::write(
            dir.path().join("auth.json"),
            r#"{"anthropic":{"type":"api_key","key":"keep-me"}}"#,
        )
        .unwrap();
        std::fs::write(
            dir.path().join("settings.json"),
            r#"{"compaction":{"enabled":true}}"#,
        )
        .unwrap();

        let (token_tx, mut token_rx) = tokio::sync::mpsc::channel::<String>(1);
        let token_router = axum::Router::new().route(
            "/oauth/token",
            axum::routing::post(move |body: String| {
                let token_tx = token_tx.clone();
                async move {
                    let _ = token_tx.send(body).await;
                    axum::Json(serde_json::json!({
                        "access_token": "acc_123",
                        "refresh_token": "ref_456",
                        "expires_in": 7200,
                        "scope": "openid profile"
                    }))
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mock_addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, token_router).await;
        });

        let settled_flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let settled_clone = std::sync::Arc::clone(&settled_flag);
        let run = spawn_pi_chatgpt_login_with(
            "https://auth.example.test/authorize",
            &format!("http://{mock_addr}/oauth/token"),
            "127.0.0.1:0".parse().unwrap(),
            dir.path().to_path_buf(),
            Duration::from_secs(10),
            move || {
                settled_clone.store(true, std::sync::atomic::Ordering::SeqCst);
                async {}
            },
        )
        .await
        .expect("spawn pi oauth");

        let view = run.view();
        assert!(view.running);
        let auth_url = view
            .lines
            .iter()
            .find(|l| l.starts_with("https://auth.example.test/authorize"))
            .expect("auth url present")
            .clone();
        let params = parse_query_pairs(auth_url.split_once('?').unwrap().1);
        let redirect_uri = params.get("redirect_uri").unwrap().clone();
        let state = params.get("state").unwrap().clone();

        // Hit the loopback callback with a mismatched state first (ignored),
        // then with the real state.
        let client = reqwest::Client::new();
        let _ = client
            .get(format!("{redirect_uri}?code=bad&state=wrong"))
            .send()
            .await
            .unwrap();
        assert!(run.view().running);

        let cb_resp = client
            .get(format!(
                "{redirect_uri}?code=auth_code_99&state={state}&client_id=issued_client_7"
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(cb_resp.status(), reqwest::StatusCode::OK);

        let form_body = token_rx.recv().await.expect("token post");
        let sent = parse_query_pairs(&form_body);
        assert_eq!(sent.get("code").map(String::as_str), Some("auth_code_99"));
        assert_eq!(
            sent.get("client_id").map(String::as_str),
            Some("issued_client_7")
        );

        for _ in 0..50 {
            if !run.view().running {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let done = run.view().done.expect("done");
        assert!(done.ok, "unexpected failure: {}", done.text);
        assert!(settled_flag.load(std::sync::atomic::Ordering::SeqCst));

        let saved_auth: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.path().join("auth.json")).unwrap()).unwrap();
        assert_eq!(saved_auth["anthropic"]["key"], "keep-me");
        assert_eq!(saved_auth["openai"]["type"], "oauth");
        assert_eq!(saved_auth["openai"]["access"], "acc_123");
        assert_eq!(saved_auth["openai"]["refresh"], "ref_456");
        assert_eq!(saved_auth["openai"]["clientId"], "issued_client_7");

        let saved_settings: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.path().join("settings.json")).unwrap())
                .unwrap();
        assert_eq!(saved_settings["compaction"]["enabled"], true);
        assert!(saved_settings["deviceId"].as_str().is_some());
    }

    #[tokio::test]
    async fn pi_chatgpt_oauth_accepts_pasted_redirect_url_fallback() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let token_router = axum::Router::new().route(
            "/oauth/token",
            axum::routing::post(|| async {
                axum::Json(serde_json::json!({
                    "access_token": "acc_paste",
                    "refresh_token": "ref_paste",
                    "expires_in": 3600
                }))
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mock_addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, token_router).await;
        });

        let run = spawn_pi_chatgpt_login_with(
            "https://auth.example.test/authorize",
            &format!("http://{mock_addr}/oauth/token"),
            "127.0.0.1:0".parse().unwrap(),
            dir.path().to_path_buf(),
            Duration::from_secs(10),
            || async {},
        )
        .await
        .expect("spawn pi oauth");

        let view = run.view();
        let auth_url = view
            .lines
            .iter()
            .find(|l| l.starts_with("https://auth.example.test/authorize"))
            .unwrap();
        let state = parse_query_pairs(auth_url.split_once('?').unwrap().1)
            .get("state")
            .unwrap()
            .clone();

        run.feed(&format!(
            "http://127.0.0.1:1455/auth/callback?code=pasted_code&state={state}&client_id=cid_paste"
        ))
        .expect("feed pasted redirect");

        for _ in 0..50 {
            if !run.view().running {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(run.view().done.expect("done").ok);
        let saved_auth: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.path().join("auth.json")).unwrap()).unwrap();
        assert_eq!(saved_auth["openai"]["access"], "acc_paste");
    }

    #[tokio::test]
    async fn pi_chatgpt_oauth_stops_when_cancelled() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let run = spawn_pi_chatgpt_login_with(
            "https://auth.example.test/authorize",
            "http://127.0.0.1:1/unused",
            "127.0.0.1:0".parse().unwrap(),
            dir.path().to_path_buf(),
            Duration::from_secs(10),
            || async {},
        )
        .await
        .expect("spawn");
        run.stop();
        for _ in 0..50 {
            if !run.view().running {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let done = run.view().done.expect("done");
        assert!(!done.ok);
        assert_eq!(done.text, "stopped");
    }

    #[tokio::test]
    async fn pi_chatgpt_oauth_cancelled_during_the_exchange_saves_nothing() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let (asked_tx, mut asked) = tokio::sync::mpsc::channel::<()>(1);
        let token_router = axum::Router::new().route(
            "/oauth/token",
            axum::routing::post(move || {
                let asked_tx = asked_tx.clone();
                async move {
                    let _ = asked_tx.send(()).await;
                    std::future::pending::<()>().await;
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mock_addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, token_router).await;
        });
        let run = spawn_pi_chatgpt_login_with(
            "https://auth.example.test/authorize",
            &format!("http://{mock_addr}/oauth/token"),
            "127.0.0.1:0".parse().unwrap(),
            dir.path().to_path_buf(),
            Duration::from_secs(20),
            || async {},
        )
        .await
        .expect("spawn");
        run.feed("http://127.0.0.1:1455/auth/callback?code=made-up")
            .expect("feed");
        asked.recv().await.expect("the exchange began");
        run.stop();
        for _ in 0..100 {
            if !run.view().running {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(run.view().done.expect("done").text, "stopped");
        assert!(!dir.path().join("auth.json").exists());
    }

    /// What a made-up ChatGPT gives for a code.
    async fn token_server(answer: serde_json::Value) -> String {
        let router = axum::Router::new().route(
            "/oauth/token",
            axum::routing::post(move || async move { axum::Json(answer) }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        format!("http://{address}/oauth/token")
    }

    /// Signs an account in at `home`, the way back from the page being
    /// `returned` with the state added.
    async fn pi_account(home: &Path, scope: &str, returned: &str) -> SignInDone {
        let token_url = token_server(serde_json::json!({
            "access_token": "access",
            "refresh_token": "refresh",
            "id_token": "made-up",
            "scope": scope,
        }))
        .await;
        let nonce = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let expected = nonce.clone();
        let verify: PiVerify = Box::new(move |token: PiIdToken| {
            Box::pin(async move {
                assert_eq!(token.jwt, "made-up");
                assert_eq!(token.client_id, "issued");
                assert_eq!(token.access, "access");
                assert_eq!(token.nonce, *expected.lock().unwrap());
                Ok(("https://issuer.test".to_string(), "person".to_string()))
            })
        });
        let run = pi_account_login(
            PiLogin {
                authorize_base: "https://auth.example.test/authorize",
                token_url: &token_url,
                bind_addr: "127.0.0.1:0".parse().unwrap(),
                agent_dir: home.to_path_buf(),
                timeout: Duration::from_secs(10),
                verify: Some(verify),
            },
            |result| result,
        )
        .unwrap();
        let lines = run.view().lines;
        let page = lines.iter().find(|line| line.contains('?')).unwrap();
        let asked = parse_query_pairs(page.split_once('?').unwrap().1);
        *nonce.lock().unwrap() = asked["nonce"].clone();
        // Without its state, a pasted code is not taken for an account.
        run.feed("code=stray&client_id=issued").unwrap();
        run.feed(&format!("{returned}&state={}", asked["state"]))
            .unwrap();
        for _ in 0..200 {
            if !run.view().running {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        run.view().done.expect("the sign-in settles")
    }

    #[tokio::test]
    async fn an_added_pi_account_knows_whose_login_it_saved() {
        let dir = tempfile::tempdir().unwrap();
        let done = pi_account(dir.path(), PI_SCOPE, "code=made-up&client_id=issued").await;
        assert!(done.ok, "{}", done.text);
        let read = |name: &str| -> serde_json::Value {
            serde_json::from_slice(&std::fs::read(dir.path().join(name)).unwrap()).unwrap()
        };
        assert_eq!(
            read(PI_IDENTITY_FILE),
            serde_json::json!({"iss": "https://issuer.test", "sub": "person", "clientId": "issued"})
        );
        assert_eq!(read("auth.json")["openai"]["clientId"], "issued");
        assert!(!dir.path().join("settings.json").exists());
    }

    #[tokio::test]
    async fn an_added_pi_account_saves_nothing_it_cannot_vouch_for() {
        for (scope, returned) in [
            (PI_SCOPE, "code=made-up"),
            (PI_SCOPE, "code=made-up&client_id=dynamic_agent_client"),
            ("openid profile", "code=made-up&client_id=issued"),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let done = pi_account(dir.path(), scope, returned).await;
            assert!(!done.ok, "{returned}");
            assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
        }
    }

    #[tokio::test]
    async fn a_pasted_address_of_another_pi_sign_in_is_refused_at_once() {
        let run = pi_account_login(
            PiLogin {
                authorize_base: "https://auth.example.test/authorize",
                token_url: "http://127.0.0.1:1/unused",
                bind_addr: "127.0.0.1:0".parse().unwrap(),
                agent_dir: tempfile::tempdir().unwrap().path().to_path_buf(),
                timeout: Duration::from_secs(10),
                verify: Some(Box::new(verify_pi_id_token)),
            },
            |result| result,
        )
        .unwrap();
        assert!(run.view().pastes_address);
        let address = "http://127.0.0.1:1455/auth/callback";
        for (pasted, why) in [
            (
                format!("{address}?code=made-up&state=other"),
                "another sign-in",
            ),
            (format!("{address}?code=made-up"), "whole address"),
            (format!("{address}?state=other"), "authorization code"),
        ] {
            let refused = run.give(&pasted, true).await.unwrap_err();
            assert!(refused.contains(why), "{refused}");
        }
        assert!(run.view().running, "it can still be done right");
        run.stop();
    }

    /// A login that waits on a port of this machine: what reached it, and the
    /// lines it printed.
    async fn waiting_app() -> (
        std::sync::Arc<std::sync::Mutex<Vec<String>>>,
        u16,
        Vec<String>,
    ) {
        let reached = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = reached.clone();
        let router = axum::Router::new().fallback(move |uri: axum::http::Uri| {
            seen.lock().unwrap().push(uri.to_string());
            async { "done" }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        let back = percent_encode(&format!("http://127.0.0.1:{port}/auth/callback"));
        let page = format!("https://auth.example.test/authorize?redirect_uri={back}&state=mine");
        (reached, port, vec!["Go to:".into(), format!("|  {page}")])
    }

    #[tokio::test]
    async fn a_pasted_address_reaches_the_app_that_waits_for_it() {
        let (reached, port, words) = waiting_app().await;
        let query = "code=made-up&client_id=made%20up&state=mine";
        for scheme in ["http://", ""] {
            let pasted = format!("{scheme}127.0.0.1:{port}/auth/callback?{query}");
            return_to_app(&words, &pasted).await.unwrap();
        }
        let path = format!("/auth/callback?{query}");
        assert_eq!(*reached.lock().unwrap(), [path.clone(), path]);
    }

    #[tokio::test]
    async fn a_pasted_address_goes_nowhere_else() {
        let (reached, port, words) = waiting_app().await;
        let (elsewhere, other, _) = waiting_app().await;
        let query = "code=made-up&state=mine";
        for pasted in [
            format!("http://127.0.0.1:{other}/auth/callback?{query}"),
            format!("http://localhost:{port}/auth/callback?{query}"),
            format!("http://example.test:{port}/auth/callback?{query}"),
            format!("http://127.0.0.1:{port}@example.test/auth/callback?{query}"),
            format!("http://someone@127.0.0.1:{port}/auth/callback?{query}"),
            format!("https://127.0.0.1:{port}/auth/callback?{query}"),
            format!("http://127.0.0.1:{port}/auth/callback/more?{query}"),
            format!("http://127.0.0.1:{port}/?{query}"),
            format!("http://127.0.0.1:{port}/auth/callback?code=made-up&state=other"),
            format!("http://127.0.0.1:{port}/auth/callback?{query}&state=other"),
            format!("http://127.0.0.1:{port}/auth/callback?code=made-up"),
            format!("http://127.0.0.1:{port}/auth/callback?state=mine"),
            "made-up".to_owned(),
        ] {
            let refused = return_to_app(&words, &pasted).await.unwrap_err();
            assert!(!refused.contains("made-up"), "{refused}");
        }
        // A page that returns to another machine is not one to follow.
        let page =
            "https://auth.example.test/?redirect_uri=http%3A%2F%2Fexample.test%3A80%2F&state=mine";
        let pasted = format!("http://example.test:80/?{query}");
        assert!(return_to_app(&[page.into()], &pasted).await.is_err());
        assert!(reached.lock().unwrap().is_empty());
        assert!(elsewhere.lock().unwrap().is_empty());
    }

    /// An App's last words can still be in the pipe when it is gone.
    #[tokio::test]
    async fn a_finished_account_sign_in_stays_silent() {
        let mut command = tokio::process::Command::new(env!("CARGO"));
        command.arg("--version");
        let (run, mut child) = spawn_piped_command(command, None, true, Takes::Line).unwrap();
        run.finish_account("Fixture", Ok(()));
        child.wait().await.unwrap();
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(run.view().lines.is_empty());

        let dir = tempfile::tempdir().unwrap();
        let catcher = PageCatcher {
            dir: dir.path().join("caught"),
        };
        std::fs::create_dir(&catcher.dir).unwrap();
        std::fs::write(catcher.file(), "https://example.test/late").unwrap();
        catcher.watch(run.clone()).await;
        assert!(run.view().page.is_none());
    }

    #[tokio::test]
    async fn only_a_key_is_taken_in_place_of_metas_page() {
        let (stdin, mut keys) = tokio::sync::mpsc::channel(1);
        let run = SignInRun {
            state: std::sync::Mutex::new(SignInView {
                running: true,
                lines: vec!["Enter this one-time code: MUSE-1234".into()],
                ..Default::default()
            }),
            stdin,
            stop: tokio::sync::Notify::new(),
            device_fallback: tokio::sync::Notify::new(),
            codex_finished: Finished::default(),
            takes: Takes::MetaKey,
        };
        for wrong in [
            "",
            " ",
            "MUSE-1234",
            "two words",
            "https://auth.meta.ai/device",
        ] {
            assert_eq!(
                run.give(wrong, true).await,
                Err(NOT_A_KEY.to_string()),
                "{wrong}"
            );
        }
        let afar = run.give("made-up-key", false).await;
        assert_eq!(afar, Err(KEY_FROM_AFAR.to_string()));
        run.give("made-up-key", true).await.unwrap();
        assert_eq!(keys.recv().await.as_deref(), Some("made-up-key\n"));
    }

    #[tokio::test]
    async fn a_muse_that_does_not_start_ends_the_sign_in() {
        let run = spawn_muse_login(Resolution::Unavailable, None, std::future::ready);
        assert!(run.view().running);
        let done = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                if let Some(done) = run.view().done {
                    return done;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the sign-in ends");
        assert!(!done.ok);
        assert_eq!(
            done.text,
            "Muse Code could not finish the sign-in. Try again."
        );
    }

    #[test]
    fn an_email_is_told_from_a_page_and_a_code() {
        assert!(names_someone("✓ Signed in as someone@example.test"));
        for line in [
            "https://example.test/device?hint=a@example.test",
            "Enter this code: AB12-CD34",
            "Installing @scope/package",
        ] {
            assert!(!names_someone(line), "{line}");
        }
    }

    #[test]
    fn ansi_dressing_is_stripped_but_words_stay() {
        assert_eq!(strip_ansi("\u{1b}[90mgrey words\u{1b}[0m"), "grey words");
        assert_eq!(strip_ansi("plain"), "plain");
        assert_eq!(
            strip_ansi("\u{1b}[?25lhidden cursor\u{1b}[?25h"),
            "hidden cursor"
        );
    }
}

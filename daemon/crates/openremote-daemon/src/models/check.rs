//! Finding out what a model server can do: whether it answers, takes the key,
//! lists models, replies, and uses a tool, in the formats the Apps speak.
//!
//! A check is a job in memory. It holds the key it was given until it is saved
//! or ten minutes have passed, whichever comes first.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Arc, Mutex as StdMutex, Weak};
use std::time::Duration;

use openremote_cloud::https::{Http, HttpError, Response};
use openremote_core::address::{self, ApiRoot};
use openremote_core::{
    Connection, ConnectionKind, ConnectionModel, EndpointAuthKind, EndpointSecret, LastCheck,
    ModelType, WireFormat,
};
use openremote_gateway::wire::probe::{self, ProbeAnswer, ProbeRequest};
use openremote_gateway::wire::{Format, UpstreamError};
use serde::Serialize;

use super::listing;
use crate::supervisor::lock_recovering;

pub(super) const LIFE: Duration = Duration::from_secs(10 * 60);
/// For anything but a model's own answer.
const PATIENCE: Duration = Duration::from_secs(10);
/// A local server may load the model first.
pub(super) const MODEL_PATIENCE: Duration = Duration::from_secs(120);
/// Unsaved checks kept at once. The oldest goes first.
const MOST: usize = 16;
/// The screen promises at most this many test messages that a model answers.
const MESSAGES: usize = 2;

const REACH: &str = "reach";
const KEY: &str = "key";
const MODELS: &str = "models";
const REPLY: &str = "reply";
const TOOLS: &str = "tools";
pub(super) const NO_TOOL: &str = "The model answered in words instead of using the test tool.";

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum StepState {
    Pending,
    Running,
    Ok,
    Failed,
    Skipped,
}

#[derive(Clone, Debug, Serialize)]
pub(super) struct Step {
    pub id: &'static str,
    pub state: StepState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// What a finished check of a new server found: the record it would become,
/// and the key it was found with.
#[derive(Clone)]
pub(super) struct Found {
    pub connection: Connection,
    pub key: Option<EndpointSecret>,
}

struct Progress {
    steps: Vec<Step>,
    done: bool,
    found: Option<Found>,
}

pub(super) struct Check {
    pub id: String,
    /// The saved connection being checked. None for a new server.
    pub saved: Option<String>,
    started: i64,
    progress: StdMutex<Progress>,
}

impl Check {
    pub fn new(saved: Option<String>) -> Self {
        let steps = [REACH, KEY, MODELS, REPLY, TOOLS].map(|id| Step {
            id,
            state: StepState::Pending,
            message: None,
        });
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            saved,
            started: openremote_core::now_ms(),
            progress: StdMutex::new(Progress {
                steps: steps.to_vec(),
                done: false,
                found: None,
            }),
        }
    }

    pub fn steps(&self) -> (Vec<Step>, bool) {
        let progress = lock_recovering(&self.progress);
        (progress.steps.clone(), progress.done)
    }

    pub fn found(&self) -> Option<Found> {
        lock_recovering(&self.progress).found.clone()
    }

    fn set(&self, id: &str, state: StepState, message: Option<String>) {
        let mut progress = lock_recovering(&self.progress);
        if let Some(step) = progress.steps.iter_mut().find(|step| step.id == id) {
            step.state = state;
            step.message = message;
        }
    }

    pub(super) fn run(&self, id: &str) {
        self.set(id, StepState::Running, None);
    }

    pub(super) fn pass(&self, id: &str) {
        self.set(id, StepState::Ok, None);
    }

    /// Closes the steps for a finished check: the failed one, and those that
    /// were not reached.
    pub(super) fn close(&self, failure: Option<&Failure>) {
        if let Some(failure) = failure {
            self.set(
                failure.step,
                StepState::Failed,
                Some(failure.message.clone()),
            );
        }
        for step in &mut lock_recovering(&self.progress).steps {
            if matches!(step.state, StepState::Pending | StepState::Running) {
                step.state = StepState::Skipped;
            }
        }
    }

    pub(super) fn finish(&self, found: Option<Found>) {
        let mut progress = lock_recovering(&self.progress);
        progress.found = found;
        progress.done = true;
    }
}

/// The checks not saved yet.
#[derive(Default)]
pub(super) struct Checks {
    open: StdMutex<HashMap<String, Arc<Check>>>,
}

impl Checks {
    pub fn get(&self, id: &str) -> Option<Arc<Check>> {
        lock_recovering(&self.open).get(id).cloned()
    }

    pub fn forget(&self, id: &str) {
        lock_recovering(&self.open).remove(id);
    }

    /// Keeps the check for its ten minutes and runs `work` within them.
    pub fn start<F>(self: &Arc<Self>, check: Arc<Check>, work: F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        {
            let mut open = lock_recovering(&self.open);
            while open.len() >= MOST {
                let oldest = open
                    .values()
                    .min_by_key(|check| check.started)
                    .map(|check| check.id.clone());
                let Some(oldest) = oldest else { break };
                open.remove(&oldest);
            }
            open.insert(check.id.clone(), Arc::clone(&check));
        }
        let checks: Weak<Self> = Arc::downgrade(self);
        let id = check.id.clone();
        drop(check);
        tokio::spawn(async move {
            let end = tokio::time::Instant::now() + LIFE;
            let _ = tokio::time::timeout_at(end, work).await;
            tokio::time::sleep_until(end).await;
            if let Some(checks) = checks.upgrade() {
                checks.forget(&id);
            }
        });
    }
}

/// The step a check stopped at, in words that hold no key.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Failure {
    pub step: &'static str,
    pub message: String,
}

impl Failure {
    pub fn at(step: &'static str, message: impl Into<String>) -> Self {
        Self {
            step,
            message: message.into(),
        }
    }
}

pub(super) fn last_check(failure: Option<&Failure>) -> LastCheck {
    LastCheck {
        ok: failure.is_none(),
        failed_step: failure.map(|failure| failure.step.to_string()),
        message: failure.map(|failure| failure.message.clone()),
        at: openremote_core::now_ms(),
    }
}

/// What a finished test leaves as the connection's own last check. When the user
/// picked one model of a working connection and only that model failed, the
/// others still work, so what was known of the connection stays.
pub(super) fn check_after(
    before: Option<LastCheck>,
    picked: bool,
    failure: Option<&Failure>,
) -> LastCheck {
    let of_the_model = failure.is_some_and(|failure| matches!(failure.step, REPLY | TOOLS));
    match before {
        Some(before) if picked && before.ok && of_the_model => before,
        _ => last_check(failure),
    }
}

/// The formats the tested model replied in, and whether it used the tool in
/// each.
pub(super) type Replies = BTreeMap<WireFormat, bool>;

fn wire(format: Format) -> WireFormat {
    match format {
        Format::Messages => WireFormat::Messages,
        Format::Responses => WireFormat::Responses,
        Format::Chat => WireFormat::Chat,
    }
}

#[derive(Clone)]
struct Auth {
    kind: EndpointAuthKind,
    key: Option<EndpointSecret>,
    /// The server may want the key sent the other way.
    open: bool,
}

impl Auth {
    fn header(&self) -> Option<(&'static str, String)> {
        let key = self.key.as_ref()?.expose_secret();
        match self.kind {
            EndpointAuthKind::None => None,
            EndpointAuthKind::Bearer => Some(("authorization", format!("Bearer {key}"))),
            EndpointAuthKind::ApiKey => Some(("x-api-key", key.to_string())),
        }
    }

    fn other(&self) -> Option<Self> {
        let kind = match self.kind {
            EndpointAuthKind::Bearer => EndpointAuthKind::ApiKey,
            EndpointAuthKind::ApiKey => EndpointAuthKind::Bearer,
            EndpointAuthKind::None => return None,
        };
        self.open.then(|| Self {
            kind,
            ..self.clone()
        })
    }
}

/// What to check.
pub(super) struct Target {
    /// Most likely first.
    pub roots: Vec<ApiRoot>,
    /// The full address of the model list, when it has a place of its own.
    pub list: Option<String>,
    /// None when the user did not say: both ways of sending a key are tried.
    pub auth_kind: Option<EndpointAuthKind>,
    pub key: Option<EndpointSecret>,
    /// The model the user picked to test.
    pub model: Option<String>,
    /// The record as it was, for a saved connection.
    pub saved: Option<Connection>,
}

/// What came of it. `connection` is complete whether or not it failed.
pub(super) struct Outcome {
    pub connection: Connection,
    pub key: Option<EndpointSecret>,
    pub failure: Option<Failure>,
}

pub(super) struct Checker<'a> {
    http: &'a Http,
    check: &'a Check,
    auth: Auth,
    list: Option<String>,
}

/// Where the server is, and what it listed.
struct Place {
    /// The roots its request paths may be under, most likely first.
    roots: Vec<ApiRoot>,
    listed_at: Option<String>,
    models: Vec<ConnectionModel>,
}

impl<'a> Checker<'a> {
    fn new(http: &'a Http, check: &'a Check, target: &Target, kind: EndpointAuthKind) -> Self {
        Self {
            http,
            check,
            auth: Auth {
                kind,
                key: target.key.clone(),
                open: target.auth_kind.is_none(),
            },
            list: target.list.clone(),
        }
    }

    /// The models a saved server lists, without a message to any of them.
    pub async fn models(
        http: &'a Http,
        saved: &Connection,
        target: Target,
    ) -> Option<Vec<ConnectionModel>> {
        let check = Check::new(None);
        let mut checker = Checker::new(http, &check, &target, saved.auth_kind);
        let mut models = checker.find(&target).await.ok()?.models;
        keep_what_is_known(&mut models, saved);
        if let Some(id) = &saved.default_model {
            if !models.iter().any(|model| model.id == *id) {
                models.push(listing::unlisted(id));
            }
        }
        Some(models)
    }

    pub async fn server(http: &'a Http, check: &'a Check, target: Target) -> Outcome {
        let kind = match (&target.key, target.auth_kind) {
            (None, _) => EndpointAuthKind::None,
            (Some(_), Some(kind)) => kind,
            (Some(_), None) => {
                let saved = target.saved.as_ref().map(|saved| saved.auth_kind);
                saved
                    .filter(|kind| *kind != EndpointAuthKind::None)
                    .unwrap_or(EndpointAuthKind::Bearer)
            }
        };
        let mut checker = Self::new(http, check, &target, kind);
        let mut connection = target.saved.clone().unwrap_or_else(|| Connection {
            id: String::new(),
            name: String::new(),
            kind: ConnectionKind::Server,
            base_url: None,
            models_path: None,
            default_model: None,
            auth_kind: kind,
            has_key: target.key.is_some(),
            account_id: None,
            account_label: None,
            enabled: true,
            formats: Vec::new(),
            models: Vec::new(),
            apps: BTreeMap::new(),
            last_check: None,
            tool_formats: Vec::new(),
            address_from_peer: false,
            created_at: 0,
            updated_at: 0,
        });
        let first = target.roots.first().cloned();
        let result = checker.examine(&target, &mut connection).await;
        if connection.base_url.is_none() {
            connection.base_url = first.as_ref().map(ApiRoot::to_saved);
        }
        if connection.name.is_empty() {
            let root = first.as_ref();
            connection.name = root
                .and_then(super::detect::usual_name)
                .or_else(|| root.map(ApiRoot::host))
                .unwrap_or("My server")
                .to_string();
        }
        let failure = result.err();
        if checker.auth.key.is_some() {
            connection.auth_kind = checker.auth.kind;
        }
        connection.last_check = Some(check_after(
            connection.last_check.take(),
            target.model.is_some(),
            failure.as_ref(),
        ));
        check.close(failure.as_ref());
        Outcome {
            connection,
            key: checker.auth.key.clone(),
            failure,
        }
    }

    async fn examine(
        &mut self,
        target: &Target,
        connection: &mut Connection,
    ) -> Result<(), Failure> {
        let mut place = match self.find(target).await {
            Ok(place) => place,
            Err(failure) => {
                super::fail_apps(&mut connection.apps, target.saved.is_none());
                return Err(failure);
            }
        };
        self.check.pass(MODELS);
        keep_what_is_known(&mut place.models, connection);
        let tested = pick(&place.models, target.model.as_deref(), connection);
        if let Some(id) = &tested {
            if !place.models.iter().any(|model| model.id == *id) {
                place.models.push(listing::unlisted(id));
            }
        }
        connection.models = place.models;
        let voice = voice_formats(&connection.models);
        let mut root = place.roots[0].clone();
        let Some(model) = tested else {
            // Only voice models. Trying one would need a recording.
            self.settle(connection, &root, place.listed_at, voice, &Replies::new());
            return Ok(());
        };

        self.check.run(REPLY);
        let mut formats = Vec::new();
        for candidate in &place.roots {
            formats = self.formats(candidate).await;
            if !formats.is_empty() {
                root = candidate.clone();
                break;
            }
        }
        let (replies, failure) = self.try_model(&root, &formats, &model).await;
        if let Some(used) = connection.models.iter_mut().find(|m| m.id == model) {
            if !replies.is_empty() {
                used.tested = true;
                used.tools = Some(replies.values().any(|used_tool| *used_tool));
            }
        }
        let tools: Vec<WireFormat> = replies
            .iter()
            .filter(|(_, used_tool)| **used_tool)
            .map(|(format, _)| *format)
            .collect();
        if let Some(failure) = &failure {
            if tools.is_empty() && worked_before(connection, &replies) {
                // One model that fails says nothing about the server's others,
                // which chats may be running on. A refused key does.
                connection.formats.retain(|format| is_chat(*format));
                connection.formats.extend(voice);
                if failure.step == KEY {
                    super::fail_apps(&mut connection.apps, false);
                }
                return Err(failure.clone());
            }
        }
        let mut answered: Vec<WireFormat> = replies.keys().copied().collect();
        // An App that speaks several takes the first, so tools count most.
        answered.sort_by_key(|format| !tools.contains(format));
        answered.extend(voice);
        connection.tool_formats = tools;
        self.settle(connection, &root, place.listed_at, answered, &replies);
        failure.map_or(Ok(()), Err)
    }

    fn settle(
        &self,
        connection: &mut Connection,
        root: &ApiRoot,
        listed_at: Option<String>,
        formats: Vec<WireFormat>,
        replies: &Replies,
    ) {
        connection.base_url = Some(root.to_saved());
        connection.formats = formats;
        // The list can be in another place than the requests.
        connection.models_path = listed_at
            .or_else(|| self.list.clone())
            .filter(|at| *at != root.url("models"));
        let chat = connection
            .models
            .iter()
            .any(|model| model.model_type == ModelType::Chat);
        let fresh = connection.id.is_empty();
        super::set_app_states(&mut connection.apps, chat, replies, fresh);
    }

    /// Reaches the server and reads its models.
    async fn find(&mut self, target: &Target) -> Result<Place, Failure> {
        self.check.run(REACH);
        let mut waiting: VecDeque<ApiRoot> = target.roots.clone().into();
        let mut reached: Vec<ApiRoot> = Vec::new();
        let mut silent: Vec<String> = Vec::new();
        let mut miss = None;
        let mut trouble = None;
        while let Some(root) = waiting.pop_front() {
            if silent.iter().any(|origin| origin == root.origin()) {
                continue;
            }
            let url = self.list.clone().unwrap_or_else(|| root.url("models"));
            let answer = match self.list(&url).await {
                Ok(answer) => answer,
                Err(error) => {
                    silent.push(root.origin().to_string());
                    miss.get_or_insert_with(|| unreachable(&error));
                    if matches!(error, HttpError::Timeout) {
                        break;
                    }
                    continue;
                }
            };
            if reached.is_empty() {
                self.check.pass(REACH);
                self.check.run(KEY);
            }
            reached.push(root.clone());
            match answer.status {
                401 | 403 => {
                    let message = if self.auth.key.is_none() {
                        "This server needs a key.".to_string()
                    } else {
                        answered(answer.status)
                    };
                    return Err(Failure::at(KEY, message));
                }
                200 => {
                    if let Some(models) = listing::read(&answer.body) {
                        self.check.pass(KEY);
                        self.check.run(MODELS);
                        if models.is_empty() && target.model.is_none() {
                            return Err(Failure::at(MODELS, "It answered with an empty list."));
                        }
                        let others = target
                            .roots
                            .iter()
                            .filter(|other| **other != root && other.origin() == root.origin());
                        return Ok(Place {
                            roots: std::iter::once(&root).chain(others).cloned().collect(),
                            listed_at: Some(url),
                            models,
                        });
                    }
                }
                300..=399 => {
                    if let Some(secure) = secure_twin(&root, &answer) {
                        if !reached.contains(&secure) && !waiting.contains(&secure) {
                            waiting.push_front(secure);
                        }
                    }
                }
                429 | 500..=599 => {
                    trouble.get_or_insert_with(|| answered(answer.status));
                }
                _ => {}
            }
        }
        if reached.is_empty() {
            let message = miss.unwrap_or_else(|| unreachable(&HttpError::Timeout));
            return Err(Failure::at(REACH, message));
        }
        self.check.pass(KEY);
        self.check.run(MODELS);
        if target.model.is_none() {
            let message = trouble.unwrap_or_else(|| "It has no list of models.".to_string());
            return Err(Failure::at(MODELS, message));
        }
        // The user named a model, so a server without a list can be tried.
        Ok(Place {
            roots: reached,
            listed_at: None,
            models: Vec::new(),
        })
    }

    async fn list(&mut self, url: &str) -> Result<Response, HttpError> {
        let answer = self.send(&self.auth, "GET", url, None, PATIENCE).await?;
        if !matches!(answer.status, 401 | 403) {
            return Ok(answer);
        }
        let Some(other) = self.auth.other() else {
            return Ok(answer);
        };
        match self.send(&other, "GET", url, None, PATIENCE).await {
            Ok(second) if !matches!(second.status, 401 | 403) => {
                self.auth = other;
                Ok(second)
            }
            _ => Ok(answer),
        }
    }

    /// The formats the server has an address for. An empty request finds out
    /// without a model answering it.
    async fn formats(&self, root: &ApiRoot) -> Vec<Format> {
        let mut found = Vec::new();
        for format in [Format::Messages, Format::Responses, Format::Chat] {
            let empty = serde_json::json!({});
            let url = root.url(format.path());
            let answer = self
                .send(&self.auth, "POST", &url, Some(&empty), PATIENCE)
                .await;
            if answer.is_ok_and(|answer| is_route(&answer)) {
                found.push(format);
            }
        }
        found
    }

    /// Asks the model for a tool call in each format, which also shows that it
    /// replies. A plain question follows only where the tool was refused.
    async fn try_model(
        &mut self,
        root: &ApiRoot,
        formats: &[Format],
        model: &str,
    ) -> (Replies, Option<Failure>) {
        let mut replies = Replies::new();
        let mut errors: Vec<Trouble> = Vec::new();
        let mut refused_tool = None;
        for format in formats {
            if replies.len() == MESSAGES {
                break;
            }
            let mut answer = self.ask(root, *format, probe::tool(*format, model)).await;
            if let Err(Trouble::Said(error)) = &answer {
                if !matches!(error.status, 401 | 402 | 403 | 429 | 503 | 529) {
                    let why = self.hide_key(&error.message);
                    answer = self.ask(root, *format, probe::reply(*format, model)).await;
                    if answer.is_ok() {
                        refused_tool = Some(why);
                    }
                }
            }
            match answer {
                Ok(answer) if answer.replied() => {
                    replies.insert(wire(*format), answer.used_tool());
                    // The key is right, however other formats take it.
                    self.auth.open = false;
                    self.check.pass(REPLY);
                    self.check.run(TOOLS);
                }
                Ok(_) => {}
                Err(trouble) => {
                    let slow = matches!(trouble, Trouble::Http(HttpError::Timeout));
                    errors.push(trouble);
                    if slow {
                        break;
                    }
                }
            }
        }
        if replies.values().any(|used_tool| *used_tool) {
            self.check.pass(TOOLS);
            return (replies, None);
        }
        let failure = if !replies.is_empty() {
            Failure::at(TOOLS, refused_tool.unwrap_or_else(|| NO_TOOL.to_string()))
        } else if formats.is_empty() {
            Failure::at(REPLY, "It has no address for chat requests.")
        } else if !errors.is_empty() && errors.iter().all(Trouble::is_key) {
            // Some servers list their models to anyone.
            let message = if self.auth.key.is_none() {
                "This server needs a key.".to_string()
            } else {
                answered(401)
            };
            Failure::at(KEY, message)
        } else {
            let said = errors.iter().find(|error| !error.is_key());
            let message = said.map_or_else(
                || "The test message got no answer.".to_string(),
                |error| self.hide_key(&error.words()),
            );
            Failure::at(REPLY, message)
        };
        (replies, Some(failure))
    }

    async fn ask(
        &mut self,
        root: &ApiRoot,
        format: Format,
        request: ProbeRequest,
    ) -> Result<ProbeAnswer, Trouble> {
        let url = root.url(request.path);
        let first = self.ask_with(&self.auth, &url, format, &request).await;
        let (Err(trouble), Some(other)) = (&first, self.auth.other()) else {
            return first;
        };
        if !trouble.is_key() {
            return first;
        }
        let second = self.ask_with(&other, &url, format, &request).await;
        if second.as_ref().is_err_and(Trouble::is_key) {
            return first;
        }
        self.auth = other;
        second
    }

    async fn ask_with(
        &self,
        auth: &Auth,
        url: &str,
        format: Format,
        request: &ProbeRequest,
    ) -> Result<ProbeAnswer, Trouble> {
        let answer = self
            .send(auth, "POST", url, Some(&request.body), MODEL_PATIENCE)
            .await
            .map_err(Trouble::Http)?;
        probe::read(format, answer.status, &answer.body).map_err(Trouble::Said)
    }

    async fn send(
        &self,
        auth: &Auth,
        method: &str,
        url: &str,
        body: Option<&serde_json::Value>,
        limit: Duration,
    ) -> Result<Response, HttpError> {
        let header = auth.header();
        // Anthropic's own servers insist on it, and others ignore it.
        let mut headers = vec![("anthropic-version", "2023-06-01")];
        if let Some((name, value)) = &header {
            headers.push((name, value.as_str()));
        }
        let body = body.map(|body| ("application/json", body.to_string().into_bytes()));
        self.http
            .request_within(limit, method, url, &headers, body)
            .await
    }

    /// Some servers repeat the key in their errors.
    fn hide_key(&self, message: &str) -> String {
        match &self.auth.key {
            Some(key) if !key.is_empty() => message.replace(key.expose_secret(), "[hidden]"),
            _ => message.to_string(),
        }
    }
}

enum Trouble {
    Http(HttpError),
    Said(UpstreamError),
}

impl Trouble {
    fn is_key(&self) -> bool {
        matches!(self, Self::Said(error) if error.status == 401)
    }

    fn words(&self) -> String {
        match self {
            Self::Http(HttpError::Timeout) => {
                "The test message got no answer within 2 minutes.".to_string()
            }
            Self::Http(_) => "The server closed the connection without an answer.".to_string(),
            Self::Said(error) => error.message.clone(),
        }
    }
}

fn is_chat(format: WireFormat) -> bool {
    !matches!(format, WireFormat::Transcribe | WireFormat::Speech)
}

/// Whether an earlier check showed more of a saved server than this one did.
fn worked_before(connection: &Connection, replies: &Replies) -> bool {
    let formats = if replies.is_empty() {
        &connection.formats
    } else {
        &connection.tool_formats
    };
    !connection.id.is_empty() && formats.iter().any(|format| is_chat(*format))
}

/// The model to test: the picked one, the connection's own, one that worked
/// before, or the first that is listed.
fn pick(
    models: &[ConnectionModel],
    picked: Option<&str>,
    connection: &Connection,
) -> Option<String> {
    let chat = || {
        models
            .iter()
            .filter(|model| model.model_type == ModelType::Chat)
    };
    picked
        .or(connection.default_model.as_deref())
        .map(str::to_string)
        .or_else(|| {
            chat()
                .find(|model| model.tested)
                .or_else(|| chat().next())
                .map(|model| model.id.clone())
        })
}

/// A new list never loses a type the user set, or what an earlier test showed.
fn keep_what_is_known(models: &mut [ConnectionModel], connection: &Connection) {
    for model in models {
        let Some(old) = connection.models.iter().find(|old| old.id == model.id) else {
            continue;
        };
        model.model_type = old.model_type;
        model.tested |= old.tested;
        model.context = model.context.or(old.context);
        model.tools = if old.tested { old.tools } else { None }.or(model.tools);
        model.images = model.images.or(old.images);
    }
}

pub(super) fn voice_formats(models: &[ConnectionModel]) -> Vec<WireFormat> {
    [
        (ModelType::SpeechToText, WireFormat::Transcribe),
        (ModelType::TextToSpeech, WireFormat::Speech),
    ]
    .into_iter()
    .filter(|(kind, _)| models.iter().any(|model| model.model_type == *kind))
    .map(|(_, format)| format)
    .collect()
}

/// A redirect from http to https on the same host. Any other redirect could
/// lead a key to someone else.
fn secure_twin(root: &ApiRoot, answer: &Response) -> Option<ApiRoot> {
    let to = answer.headers.get("location")?.to_str().ok()?;
    let name = |root: &ApiRoot| {
        let host = root.host();
        let end = host.rfind(':').filter(|at| !host[*at..].contains(']'));
        host[..end.unwrap_or(host.len())].to_string()
    };
    let twin = address::candidates(to).ok()?.into_iter().next()?;
    (!root.is_https() && twin.is_https() && name(&twin) == name(root)).then_some(twin)
}

/// Whether an empty request reached something that takes requests.
fn is_route(answer: &Response) -> bool {
    let text = || {
        let start = &answer.body[..answer.body.len().min(2000)];
        String::from_utf8_lossy(start).to_ascii_lowercase()
    };
    match answer.status {
        // "No such model" is said by a route that exists.
        404 => {
            let text = text();
            text.starts_with('{') && text.contains("model") && !text.contains("/v1/")
        }
        300..=399 | 405 | 501 => false,
        200..=299 => {
            let text = text();
            text.starts_with(['{', 'd', 'e', ':']) && !text.contains("unexpected endpoint")
        }
        _ => true,
    }
}

fn answered(status: u16) -> String {
    let reason = axum::http::StatusCode::from_u16(status)
        .ok()
        .and_then(|status| status.canonical_reason());
    match reason {
        Some(reason) => format!("It answered {status} {reason}."),
        None => format!("It answered {status}."),
    }
}

fn unreachable(error: &HttpError) -> String {
    match error {
        HttpError::Timeout => "Nothing answered at this address within 10 seconds.",
        HttpError::Connect(_) => "Nothing is listening at this address.",
        HttpError::Url(_) => "That doesn't look like a server address.",
        HttpError::Protocol(why) if why.starts_with("TLS") => {
            "RMA could not make a secure connection to this address."
        }
        HttpError::Protocol(_) => "Something is there, but it does not answer like a web server.",
    }
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(status: u16, body: &str) -> Response {
        Response {
            status,
            headers: Default::default(),
            body: body.as_bytes().to_vec(),
        }
    }

    #[test]
    fn an_empty_request_tells_a_route_from_a_missing_page() {
        for (status, body, route) in [
            (400, r#"{"error":"model is required"}"#, true),
            (401, "", true),
            (404, r#"{"error":{"message":"model not found"}}"#, true),
            (404, r#"{"detail":"Not Found"}"#, false),
            (404, "404 page not found", false),
            (405, "", false),
            (200, r#"{"error":"Unexpected endpoint or method."}"#, false),
            (200, "<!doctype html>", false),
            (307, "", false),
        ] {
            assert_eq!(is_route(&answer(status, body)), route, "{status} {body}");
        }
    }

    #[test]
    fn only_the_same_host_over_https_is_followed() {
        let root = |address: &str| ApiRoot::saved(address).unwrap();
        let to = |location: &str| {
            let mut reply = answer(301, "");
            reply.headers.insert("location", location.parse().unwrap());
            secure_twin(&root("http://api.example.com/v1"), &reply)
        };
        assert_eq!(
            to("https://api.example.com/v1/models"),
            Some(root("https://api.example.com/v1"))
        );
        assert_eq!(to("https://elsewhere.example/v1/models"), None);
        assert_eq!(to("http://api.example.com/login"), None);
        assert_eq!(to("/login"), None);
    }

    #[test]
    fn an_error_never_repeats_the_key() {
        let http = Http::new();
        let check = Check::new(None);
        let checker = Checker {
            http: &http,
            check: &check,
            auth: Auth {
                kind: EndpointAuthKind::Bearer,
                key: Some(EndpointSecret::new("hunter2".into())),
                open: true,
            },
            list: None,
        };
        assert_eq!(checker.hide_key("bad key hunter2."), "bad key [hidden].");
    }

    #[tokio::test(start_paused = true)]
    async fn a_check_and_its_key_are_gone_after_ten_minutes() {
        let checks = Arc::new(Checks::default());
        let check = Arc::new(Check::new(None));
        let id = check.id.clone();
        let weak = Arc::downgrade(&check);
        checks.start(check, async {});
        tokio::time::sleep(LIFE - Duration::from_secs(1)).await;
        assert!(checks.get(&id).is_some());
        tokio::time::sleep(Duration::from_secs(2)).await;
        assert!(checks.get(&id).is_none());
        assert!(weak.upgrade().is_none());
    }
}

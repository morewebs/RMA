//! The local gateway: a loopback server that takes an App's requests in the
//! App's own format and passes them on in the format the model source speaks.
//!
//! Each App process gets a [`Grant`]: an address and a token good for one chat
//! on one connection, which stops working when the grant is dropped. The App
//! never sees the source's key. Every request without a live token gets the
//! same answer, whatever else is wrong with it, so another program or a web
//! page learns nothing. Nothing here is written to a log.

use std::collections::HashMap;
use std::convert::Infallible;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

use crate::wire::{
    self, ModelLimits, SseDecoder, SseEvent, Translator, UpstreamError, WireError, collect,
    messages_to_chat, messages_to_responses, plan, responses_to_chat,
};

#[cfg(test)]
mod tests;

/// Room for a long conversation with pictures in it.
const LARGEST_REQUEST: usize = 64 * 1024 * 1024;
const LARGEST_ANSWER: usize = 64 * 1024 * 1024;
const LARGEST_ERROR: usize = 256 * 1024;
const CONNECT: Duration = Duration::from_secs(15);
/// A local server may load a model before it answers, and a model may think
/// this long without a word.
const LONGEST_SILENCE: Duration = Duration::from_secs(10 * 60);
/// How often an App hears that its answer is still coming.
const BEAT: Duration = Duration::from_secs(15);

/// What the model source of a grant speaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Speaks {
    Responses,
    Chat,
    /// A ChatGPT plan: Responses, within the plan's limits.
    Plan,
}

impl Speaks {
    /// The request path, as `openremote_core::address::ApiRoot::url` takes it.
    pub fn path(self) -> &'static str {
        match self {
            Self::Chat => wire::Format::Chat.path(),
            Self::Responses | Self::Plan => wire::Format::Responses.path(),
        }
    }
}

/// What one token is good for.
#[derive(Clone, Debug)]
pub struct Access {
    pub chat: String,
    pub connection: String,
    pub app: String,
    pub speaks: Speaks,
    /// The model of the chat. It also answers for a name the source does not
    /// have, such as the small model an App picks for its own chores.
    pub model: ModelLimits,
    /// The source's other models, which the App may ask for by name.
    pub others: Vec<ModelLimits>,
}

/// Where a request goes, with the credential. No `Debug`: it holds the key.
pub struct Target {
    pub url: String,
    pub headers: Vec<(&'static str, String)>,
}

pub type Finding = Pin<Box<dyn Future<Output = Result<Target, UpstreamError>> + Send>>;

/// Asked for every request, so a key that was replaced, a connection that was
/// turned off and a renewed token all count at once.
pub trait Upstreams: Send + Sync + 'static {
    fn target(&self, access: &Access) -> Finding;
}

struct Shared {
    port: u16,
    grants: Mutex<HashMap<String, Arc<Access>>>,
    upstreams: Arc<dyn Upstreams>,
    http: reqwest::Client,
}

impl Shared {
    fn grants(&self) -> MutexGuard<'_, HashMap<String, Arc<Access>>> {
        self.grants.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Only a program that was given a token, talking to this address itself.
    /// A page in a browser sends an Origin, or a Host of its own.
    fn admit(&self, headers: &HeaderMap) -> Option<Arc<Access>> {
        let only = |name: header::HeaderName| {
            let mut all = headers.get_all(name).iter();
            match (all.next(), all.next()) {
                (Some(value), None) => value.to_str().ok(),
                _ => None,
            }
        };
        let host = only(header::HOST)?;
        let here = ["127.0.0.1", "localhost"]
            .iter()
            .any(|name| host.eq_ignore_ascii_case(&format!("{name}:{}", self.port)));
        if !here || headers.contains_key(header::ORIGIN) {
            return None;
        }
        let token = only(header::AUTHORIZATION)
            .and_then(|value| value.split_once(' '))
            .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"))
            .map(|(_, token)| token.trim())
            .or_else(|| only(header::HeaderName::from_static("x-api-key")))?;
        self.grants().get(token).cloned()
    }
}

/// The running server. Dropping it stops the listening.
pub struct Gateway {
    shared: Arc<Shared>,
    serving: tokio::task::JoinHandle<()>,
}

impl Gateway {
    /// Listens on a free loopback port. Call it from inside a tokio runtime.
    pub fn start(upstreams: Arc<dyn Upstreams>) -> std::io::Result<Self> {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
        listener.set_nonblocking(true)?;
        let listener = tokio::net::TcpListener::from_std(listener)?;
        // No proxy, as for the rest of RMA's requests. No redirects: one could
        // lead a key to another server.
        let http = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(CONNECT)
            .build()
            .map_err(std::io::Error::other)?;
        let shared = Arc::new(Shared {
            port: listener.local_addr()?.port(),
            grants: Mutex::default(),
            upstreams,
            http,
        });
        let router = Router::new()
            .fallback(handle)
            .with_state(Arc::clone(&shared));
        let serving = tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        Ok(Self { shared, serving })
    }

    /// Opens the gateway to one App process.
    pub fn grant(&self, access: Access) -> Grant {
        let token = format!(
            "rma-{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        );
        self.shared.grants().insert(token.clone(), Arc::new(access));
        Grant {
            base_url: format!("http://127.0.0.1:{}", self.shared.port),
            token,
            shared: Arc::downgrade(&self.shared),
        }
    }
}

impl Drop for Gateway {
    fn drop(&mut self) {
        self.serving.abort();
    }
}

/// One App process's way in. Its token is refused once this is dropped.
pub struct Grant {
    /// Without `/v1`.
    pub base_url: String,
    token: String,
    shared: Weak<Shared>,
}

impl Grant {
    pub fn token(&self) -> &str {
        &self.token
    }
}

impl Drop for Grant {
    fn drop(&mut self) {
        if let Some(shared) = self.shared.upgrade() {
            shared.grants().remove(&self.token);
        }
    }
}

impl std::fmt::Debug for Grant {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Grant([redacted])")
    }
}

/// The format of the App's request, and so of its answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asked {
    Messages,
    Responses,
}

impl Asked {
    fn refuse(self, error: &UpstreamError) -> Response {
        let body = match self {
            Self::Messages => error.messages(),
            Self::Responses => error.responses(),
        };
        answer(error.status, &body)
    }

    /// Keeps the App waiting without adding to the answer.
    fn beat(self) -> String {
        match self {
            Self::Messages => wire::messages_ping().encode(),
            Self::Responses => ": still working\n\n".to_string(),
        }
    }
}

async fn handle(State(shared): State<Arc<Shared>>, request: Request) -> Response {
    let Some(access) = shared.admit(request.headers()) else {
        return answer(
            403,
            &json!({"type":"error","error":{"type":"permission_error","message":"Not allowed."}}),
        );
    };
    let (parts, body) = request.into_parts();
    let asked = match (&parts.method, parts.uri.path()) {
        (&Method::GET, "/v1/models") => return answer(200, &models(&access)),
        (&Method::POST, "/v1/messages" | "/v1/messages/count_tokens") => Asked::Messages,
        (&Method::POST, "/v1/responses") => Asked::Responses,
        _ => {
            return answer(
                404,
                &json!({"type":"error","error":{"type":"not_found_error","message":"RMA has no such request."}}),
            );
        }
    };
    let Ok(body) = axum::body::to_bytes(body, LARGEST_REQUEST).await else {
        return asked.refuse(&failed(413, "This request is too large."));
    };
    let Ok(body) = serde_json::from_slice::<Value>(&body) else {
        return asked.refuse(&failed(400, "This request is not valid JSON."));
    };
    if parts.uri.path().ends_with("/count_tokens") {
        return answer(200, &json!({"input_tokens": wire::estimate_tokens(&body)}));
    }
    match relay(&shared, &access, asked, body).await {
        Ok(response) => response,
        Err(error) => asked.refuse(&error),
    }
}

fn models(access: &Access) -> Value {
    let data: Vec<Value> = std::iter::once(&access.model)
        .chain(&access.others)
        .map(|model| {
            json!({"id": model.id, "object": "model", "type": "model", "display_name": model.id})
        })
        .collect();
    json!({"object": "list", "data": data, "has_more": false})
}

/// A request ready for the source, and the reader of its answer.
struct Work {
    body: Value,
    wants_stream: bool,
    reader: Box<dyn Translator>,
    /// Turns the source's refusal into the App's format.
    error: fn(u16, &[u8]) -> (u16, Value),
}

fn prepare(
    asked: Asked,
    speaks: Speaks,
    mut body: Value,
    model: &ModelLimits,
) -> Result<Work, WireError> {
    Ok(match (asked, speaks) {
        (Asked::Messages, Speaks::Chat) => {
            let sent = messages_to_chat::request(body, model)?;
            Work {
                body: sent.body,
                wants_stream: sent.reply.wants_stream,
                reader: Box::new(messages_to_chat::Stream::new(sent.reply)),
                error: messages_to_chat::error,
            }
        }
        (Asked::Messages, Speaks::Responses | Speaks::Plan) => {
            let sent = messages_to_responses::request(body, model)?;
            let body = if speaks == Speaks::Plan {
                plan::prepare(sent.body)?.body
            } else {
                sent.body
            };
            Work {
                body,
                wants_stream: sent.reply.wants_stream,
                reader: Box::new(messages_to_responses::Stream::new(sent.reply)),
                error: messages_to_responses::error,
            }
        }
        (Asked::Responses, Speaks::Chat) => {
            let sent = responses_to_chat::request(body, model)?;
            Work {
                body: sent.body,
                wants_stream: sent.reply.wants_stream,
                reader: Box::new(responses_to_chat::Stream::new(sent.reply)),
                error: responses_to_chat::error,
            }
        }
        (Asked::Responses, Speaks::Plan) => {
            body["model"] = json!(model.id);
            let sent = plan::prepare(body)?;
            Work {
                body: sent.body,
                wants_stream: sent.reply.wants_stream,
                reader: Box::new(plan::Stream::new()),
                error: plan::error,
            }
        }
        // The App and the source speak the same format, so the App is given
        // the source's own address and never comes here.
        (Asked::Responses, Speaks::Responses) => {
            return Err(WireError {
                status: 400,
                code: "invalid_request_error".into(),
                message: "This chat can't use this request.".into(),
            });
        }
    })
}

async fn relay(
    shared: &Shared,
    access: &Access,
    asked: Asked,
    body: Value,
) -> Result<Response, UpstreamError> {
    let named = body["model"].as_str().unwrap_or_default();
    let model = access
        .others
        .iter()
        .find(|model| model.id == named)
        .unwrap_or(&access.model);
    let work = prepare(asked, access.speaks, body, model).map_err(|error| error.as_upstream())?;
    let target = shared.upstreams.target(access).await?;
    let mut request = shared
        .http
        .post(&target.url)
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::ACCEPT, "text/event-stream")
        .body(work.body.to_string());
    for (name, value) in &target.headers {
        request = request.header(*name, value);
    }
    let response = match tokio::time::timeout(LONGEST_SILENCE, request.send()).await {
        Ok(Ok(response)) => response,
        Ok(Err(error)) if error.is_connect() => {
            return Err(failed(502, "The model server isn't answering."));
        }
        Ok(Err(_)) => return Err(failed(502, "The connection to the model server broke.")),
        Err(_) => return Err(failed(504, "The model server took too long to answer.")),
    };
    let status = response.status().as_u16();
    if !response.status().is_success() {
        let said = whole(response, LARGEST_ERROR).await.unwrap_or_default();
        let (status, body) = (work.error)(status, hide(&said, &target).as_bytes());
        return Ok(answer(status, &body));
    }
    let as_json = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|kind| kind.to_str().ok())
        .is_some_and(|kind| kind.to_ascii_lowercase().contains("json"));
    let mut reader = work.reader;
    if as_json {
        let events = match whole(response, LARGEST_ANSWER).await {
            Some(raw) => match serde_json::from_slice(&raw) {
                Ok(value) => reader.whole(value),
                Err(_) => reader.finish(),
            },
            None => reader.finish(),
        };
        if !work.wants_stream {
            return Ok(collected(asked, &events));
        }
        let text: String = events.iter().map(SseEvent::encode).collect();
        return Ok(event_stream(Body::from(text)));
    }
    let mut answering = Answering {
        response,
        decoder: SseDecoder::default(),
        reader,
        silent: Duration::ZERO,
        over: false,
    };
    if !work.wants_stream {
        let mut events = Vec::new();
        while let Some(step) = answering.next().await {
            if let Step::Events(more) = step {
                events.extend(more);
            }
        }
        return Ok(collected(asked, &events));
    }
    let stream = futures_util::stream::unfold(answering, move |mut answering| async move {
        let text = match answering.next().await? {
            Step::Events(events) => events.iter().map(SseEvent::encode).collect(),
            Step::Quiet => asked.beat(),
        };
        Some((Ok::<String, Infallible>(text), answering))
    });
    Ok(event_stream(Body::from_stream(stream)))
}

enum Step {
    Events(Vec<SseEvent>),
    /// Nothing came for one [`BEAT`].
    Quiet,
}

/// An answer on its way through. Dropped when the App hangs up, which hangs up
/// on the source too.
struct Answering {
    response: reqwest::Response,
    decoder: SseDecoder,
    reader: Box<dyn Translator>,
    silent: Duration,
    over: bool,
}

impl Answering {
    async fn next(&mut self) -> Option<Step> {
        while !self.over {
            let mut events = Vec::new();
            match tokio::time::timeout(BEAT, self.response.chunk()).await {
                Err(_) => {
                    self.silent += BEAT;
                    if self.silent < LONGEST_SILENCE {
                        return Some(Step::Quiet);
                    }
                    self.over = true;
                }
                Ok(Ok(Some(chunk))) => {
                    self.silent = Duration::ZERO;
                    match self.decoder.push(&chunk) {
                        Ok(read) => {
                            for event in read {
                                events.extend(self.reader.push(event));
                            }
                        }
                        Err(_) => self.over = true,
                    }
                }
                Ok(Ok(None)) => {
                    self.over = true;
                    if let Some(event) = self.decoder.finish() {
                        events.extend(self.reader.push(event));
                    }
                }
                Ok(Err(_)) => self.over = true,
            }
            if self.over {
                events.extend(self.reader.finish());
            }
            if !events.is_empty() {
                return Some(Step::Events(events));
            }
        }
        None
    }
}

/// The whole body, or None when it is too long, stalls or breaks off.
async fn whole(mut response: reqwest::Response, most: usize) -> Option<Vec<u8>> {
    let mut body = Vec::new();
    loop {
        let chunk = tokio::time::timeout(LONGEST_SILENCE, response.chunk()).await;
        match chunk.ok()?.ok()? {
            Some(chunk) if body.len() + chunk.len() <= most => body.extend_from_slice(&chunk),
            Some(_) => return None,
            None => return Some(body),
        }
    }
}

/// Some servers repeat the key they refused.
fn hide(said: &[u8], target: &Target) -> String {
    let mut said = String::from_utf8_lossy(said).into_owned();
    for (_, value) in &target.headers {
        let secret = value.strip_prefix("Bearer ").unwrap_or(value);
        if secret.len() >= 4 {
            said = said.replace(secret, "[hidden]");
        }
    }
    said
}

fn failed(status: u16, message: &str) -> UpstreamError {
    let code = if status < 500 {
        "invalid_request_error"
    } else {
        "upstream_error"
    };
    UpstreamError {
        status,
        code: code.into(),
        message: message.into(),
    }
}

fn collected(asked: Asked, events: &[SseEvent]) -> Response {
    let read = match asked {
        Asked::Messages => collect::messages(events),
        Asked::Responses => collect::responses(events),
    };
    match read {
        Ok(body) => answer(200, &body),
        Err((status, body)) => answer(status, &body),
    }
}

fn answer(status: u16, body: &Value) -> Response {
    let status = StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY);
    let kind = [(header::CONTENT_TYPE, "application/json")];
    (status, kind, body.to_string()).into_response()
}

fn event_stream(body: Body) -> Response {
    let headers = [
        (header::CONTENT_TYPE, "text/event-stream"),
        (header::CACHE_CONTROL, "no-cache"),
    ];
    (headers, body).into_response()
}

//! Speech for plugins: a recording turned into text, or text read aloud, with
//! the voice model the user chose in Models.
//!
//! The plugin names no server and picks no model. It gets the words or the
//! audio, and the model's name. No refusal repeats the server's own words,
//! which can hold its address or a part of the key.

use std::sync::Mutex as StdMutex;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use openremote_cloud::https::{Http, HttpError, Response};
use openremote_core::address::ApiRoot;
use openremote_core::{
    Connection, EndpointAuthKind, EndpointSecret, InstalledPlugin, ModelType, PluginPower, Store,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::supervisor::lock_recovering;

/// The most audio a console plugin may send or get back, in bytes. The common
/// services take no more.
pub(crate) const MOST_IN_CONSOLE: usize = 25 * 1024 * 1024;
/// The same for a process plugin, whose messages are one line of 16 MB.
pub(crate) const MOST_IN_A_LINE: usize = 10 * 1024 * 1024;
const PATIENCE: Duration = Duration::from_secs(300);
/// A transcript is small. This is far past any real one.
const MOST_ANSWER: usize = 4 * 1024 * 1024;
const MOST_TEXT: usize = 100_000;
/// OpenAI's servers insist on a voice, and others know this one's name.
const ANY_VOICE: &str = "alloy";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Task {
    Transcribe,
    Speak,
}

impl Task {
    /// The task behind a kind of model, by the word plugins use for it.
    pub(crate) fn named(kind: &str) -> Option<Self> {
        match kind {
            "speech_to_text" => Some(Self::Transcribe),
            "text_to_speech" => Some(Self::Speak),
            _ => None,
        }
    }

    fn kind(self) -> ModelType {
        match self {
            Self::Transcribe => ModelType::SpeechToText,
            Self::Speak => ModelType::TextToSpeech,
        }
    }

    fn power(self) -> PluginPower {
        match self {
            Self::Transcribe => PluginPower::SpeechToText,
            Self::Speak => PluginPower::TextToSpeech,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Why {
    NoPower,
    /// Nothing is chosen for this kind.
    NoModel(ModelType),
    /// The chosen model can't be used until the user changes something.
    Unusable,
    BadRequest,
    TooLarge,
    Server,
    Late,
}

/// Why a call failed, in words the plugin may show.
#[derive(Debug)]
pub(crate) struct Refusal {
    pub why: Why,
    pub message: String,
}

fn refuse(why: Why, message: impl Into<String>) -> Refusal {
    Refusal {
        why,
        message: message.into(),
    }
}

struct Chosen {
    connection: Connection,
    model: String,
}

fn choice(
    store: &StdMutex<Store>,
    plugin: &InstalledPlugin,
    task: Task,
) -> Result<Chosen, Refusal> {
    if !plugin.powers.contains(&task.power()) {
        let what = match task {
            Task::Transcribe => "turn speech into text",
            Task::Speak => "read text aloud",
        };
        return Err(refuse(
            Why::NoPower,
            format!(
                "{} may not {what}: that power was not approved when it was installed",
                plugin.name
            ),
        ));
    }
    let found = lock_recovering(store).resolve_model_default(task.kind(), Some(&plugin.id()));
    match found {
        Ok(Some((connection, model))) => Ok(Chosen { connection, model }),
        Ok(None) => {
            let what = match task {
                Task::Transcribe => "speech to text",
                Task::Speak => "text to speech",
            };
            Err(refuse(
                Why::NoModel(task.kind()),
                format!("No {what} model is set. Choose one in Models."),
            ))
        }
        // The store's words name the connection, which can be an address.
        Err(_) => Err(refuse(
            Why::Unusable,
            "The chosen voice model can't be used now. Check it in Models.",
        )),
    }
}

/// The model a call would use now, or the refusal it would get.
pub(crate) fn chosen(
    store: &StdMutex<Store>,
    plugin: &InstalledPlugin,
    task: Task,
) -> Result<Value, Refusal> {
    let chosen = choice(store, plugin, task)?;
    Ok(json!({ "model": chosen.model }))
}

/// Does the task for a plugin. `most` bounds the audio either way.
pub(crate) async fn run(
    store: &StdMutex<Store>,
    plugin: &InstalledPlugin,
    task: Task,
    params: Value,
    most: usize,
) -> Result<Value, Refusal> {
    let Chosen { connection, model } = choice(store, plugin, task)?;
    let key = lock_recovering(store)
        .connection_key(&connection.id)
        .map_err(|_| {
            refuse(
                Why::Unusable,
                "The voice server's key can't be read. Enter it again in Models.",
            )
        })?;
    let root = ApiRoot::saved(connection.base_url.as_deref().unwrap_or_default())
        .map_err(|_| refuse(Why::Unusable, "Check the voice server in Models."))?;
    let answer = match task {
        Task::Transcribe => {
            let recording = Recording::read(params, most)?;
            let (content_type, body) = recording.form(&model);
            let url = root.url("audio/transcriptions");
            let reply = send(&url, &connection, key, content_type, body, MOST_ANSWER).await?;
            let text = words(&reply)?;
            json!({ "text": text, "model": model })
        }
        Task::Speak => {
            let body = speech_request(params, &model)?;
            let url = root.url("audio/speech");
            let kind = "application/json".to_string();
            let reply = send(&url, &connection, key, kind, body, most).await?;
            let mime = audio_type(&reply)?;
            json!({ "audio": STANDARD.encode(&reply.body), "mime": mime, "model": model })
        }
    };
    note_answered(store, &connection.id, &model);
    Ok(answer)
}

fn read<T: DeserializeOwned>(params: Value) -> Result<T, Refusal> {
    serde_json::from_value(params)
        .map_err(|_| refuse(Why::BadRequest, "The request is missing something."))
}

// ---- a recording ----

#[derive(Deserialize)]
struct TranscribeParams {
    audio: String,
    #[serde(default)]
    mime: Option<String>,
    #[serde(default)]
    language: Option<String>,
    #[serde(default)]
    prompt: Option<String>,
}

struct Recording {
    audio: Vec<u8>,
    mime: &'static str,
    file: &'static str,
    language: Option<String>,
    prompt: Option<String>,
}

/// The kinds of audio servers read. They go by the file's name as much as by
/// its type.
const AUDIO: [(&str, &str, &str); 14] = [
    ("audio/webm", "audio/webm", "speech.webm"),
    ("video/webm", "audio/webm", "speech.webm"),
    ("audio/ogg", "audio/ogg", "speech.ogg"),
    ("audio/opus", "audio/ogg", "speech.ogg"),
    ("audio/mp4", "audio/mp4", "speech.mp4"),
    ("video/mp4", "audio/mp4", "speech.mp4"),
    ("audio/m4a", "audio/mp4", "speech.m4a"),
    ("audio/x-m4a", "audio/mp4", "speech.m4a"),
    ("audio/mpeg", "audio/mpeg", "speech.mp3"),
    ("audio/mp3", "audio/mpeg", "speech.mp3"),
    ("audio/wav", "audio/wav", "speech.wav"),
    ("audio/x-wav", "audio/wav", "speech.wav"),
    ("audio/wave", "audio/wav", "speech.wav"),
    ("audio/flac", "audio/flac", "speech.flac"),
];

impl Recording {
    fn read(params: Value, most: usize) -> Result<Self, Refusal> {
        let params: TranscribeParams = read(params)?;
        let too_large = || {
            let limit = most / (1024 * 1024);
            refuse(
                Why::TooLarge,
                format!("The recording is over {limit} MB. Try a shorter one."),
            )
        };
        if params.audio.len() / 4 * 3 > most + 3 {
            return Err(too_large());
        }
        let audio = STANDARD
            .decode(&params.audio)
            .map_err(|_| refuse(Why::BadRequest, "The audio is not base64."))?;
        if audio.is_empty() {
            return Err(refuse(Why::BadRequest, "There is no audio to write down."));
        }
        if audio.len() > most {
            return Err(too_large());
        }
        let given = params.mime.unwrap_or_default().to_ascii_lowercase();
        let given = given.split(';').next().unwrap_or_default().trim();
        let given = if given.is_empty() {
            "audio/webm"
        } else {
            given
        };
        let (_, mime, file) = AUDIO
            .into_iter()
            .find(|(known, _, _)| *known == given)
            .ok_or_else(|| {
                refuse(
                    Why::BadRequest,
                    "Send WebM, Ogg, MP4, MP3, WAV or FLAC audio.",
                )
            })?;
        let words = |text: Option<String>| {
            text.map(|text| text.trim().to_string())
                .filter(|text| !text.is_empty())
        };
        let (language, prompt) = (words(params.language), words(params.prompt));
        if [&language, &prompt]
            .into_iter()
            .flatten()
            .any(|text| text.len() > MOST_TEXT)
        {
            return Err(refuse(Why::BadRequest, "The prompt is too long."));
        }
        Ok(Self {
            audio,
            mime,
            file,
            language,
            prompt,
        })
    }

    /// The upload as a form, with its content type.
    fn form(self, model: &str) -> (String, Vec<u8>) {
        // Random, so nothing in the recording or the words can end a part.
        let boundary = format!("rma-{}", uuid::Uuid::new_v4().simple());
        let mut body = Vec::with_capacity(self.audio.len() + 1024);
        let fields = [
            ("model", Some(model)),
            ("response_format", Some("json")),
            ("language", self.language.as_deref()),
            ("prompt", self.prompt.as_deref()),
        ];
        for (name, value) in fields {
            let Some(value) = value else { continue };
            let part = format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
            );
            body.extend_from_slice(part.as_bytes());
        }
        let head = format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{}\"\r\nContent-Type: {}\r\n\r\n",
            self.file, self.mime
        );
        body.extend_from_slice(head.as_bytes());
        body.extend_from_slice(&self.audio);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        (format!("multipart/form-data; boundary={boundary}"), body)
    }
}

fn words(reply: &Response) -> Result<String, Refusal> {
    reply.json()["text"]
        .as_str()
        .map(|text| text.trim().to_string())
        .ok_or_else(|| refuse(Why::Server, "The voice server sent no text back."))
}

// ---- speech ----

#[derive(Deserialize)]
struct SpeakParams {
    text: String,
    #[serde(default)]
    voice: Option<String>,
}

fn speech_request(params: Value, model: &str) -> Result<Vec<u8>, Refusal> {
    let params: SpeakParams = read(params)?;
    let text = params.text.trim();
    if text.is_empty() {
        return Err(refuse(Why::BadRequest, "There is no text to read."));
    }
    if text.len() > MOST_TEXT {
        return Err(refuse(
            Why::TooLarge,
            "The text is too long to read at once. Send it in parts.",
        ));
    }
    let voice = params.voice.as_deref().map(str::trim);
    let voice = voice.filter(|voice| !voice.is_empty()).unwrap_or(ANY_VOICE);
    let body = json!({
        "model": model,
        "input": text,
        "voice": voice,
        "response_format": "mp3",
    });
    Ok(body.to_string().into_bytes())
}

/// The audio's type. Some servers send audio without naming one, and some
/// answer an error page with a 200.
fn audio_type(reply: &Response) -> Result<String, Refusal> {
    let given = reply.headers.get("content-type");
    let given = given.and_then(|value| value.to_str().ok());
    let given = given.unwrap_or_default().to_ascii_lowercase();
    let given = given.split(';').next().unwrap_or_default().trim();
    let unnamed = ["", "application/octet-stream", "binary/octet-stream"].contains(&given);
    if reply.body.is_empty() || !(unnamed || given.starts_with("audio/")) {
        return Err(refuse(Why::Server, "The voice server sent no audio back."));
    }
    Ok(if unnamed { "audio/mpeg" } else { given }.to_string())
}

// ---- the server ----

async fn send(
    url: &str,
    connection: &Connection,
    key: Option<EndpointSecret>,
    content_type: String,
    body: Vec<u8>,
    most: usize,
) -> Result<Response, Refusal> {
    let auth = key.and_then(|key| match connection.auth_kind {
        EndpointAuthKind::None => None,
        EndpointAuthKind::Bearer => {
            Some(("authorization", format!("Bearer {}", key.expose_secret())))
        }
        EndpointAuthKind::ApiKey => Some(("x-api-key", key.expose_secret().to_string())),
    });
    let headers: Vec<(&str, &str)> = auth
        .iter()
        .map(|(name, value)| (*name, value.as_str()))
        .collect();
    let sent = Http::new()
        .request_sized(
            PATIENCE,
            most,
            "POST",
            url,
            &headers,
            Some((&content_type, body)),
        )
        .await;
    match sent {
        Ok(reply) if (200..300).contains(&reply.status) => Ok(reply),
        Ok(reply) => Err(turned_down(reply.status)),
        Err(HttpError::Timeout) => {
            Err(refuse(Why::Late, "The voice server didn't answer in time."))
        }
        Err(HttpError::Protocol(_)) => Err(refuse(
            Why::Server,
            "The voice server's answer could not be read.",
        )),
        Err(HttpError::Connect(_) | HttpError::Url(_)) => {
            Err(refuse(Why::Server, "The voice server isn't answering."))
        }
    }
}

fn turned_down(status: u16) -> Refusal {
    let (why, message) = match status {
        401 | 403 => (
            Why::Unusable,
            "The voice server refused its key. Replace it in Models.".to_string(),
        ),
        404 => (
            Why::Unusable,
            "The voice server doesn't have this model. Choose another in Models.".to_string(),
        ),
        413 => (
            Why::TooLarge,
            "That is too long for the voice server. Try a shorter one.".to_string(),
        ),
        429 => (
            Why::Server,
            "The voice server is busy, or its account is out of credit. Try again in a moment."
                .to_string(),
        ),
        status => (
            Why::Server,
            format!("The voice server could not do this (error {status})."),
        ),
    };
    refuse(why, message)
}

/// The model answered, so it no longer counts as untested.
fn note_answered(store: &StdMutex<Store>, id: &str, model: &str) {
    let mut store = lock_recovering(store);
    let Ok(mut connection) = store.connection(id).cloned() else {
        return;
    };
    let mut models = connection.models.iter_mut();
    let Some(used) = models.find(|known| known.id == model && !known.tested) else {
        return;
    };
    used.tested = true;
    if let Err(error) = store.put_connection(connection, None) {
        eprintln!("warning: a model connection could not be saved: {error}");
    }
}

#[cfg(test)]
mod tests;

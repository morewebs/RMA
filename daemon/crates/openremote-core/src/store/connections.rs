//! The store's model connections.
//!
//! They live beside `state.json`, not in it: the records in
//! `connections.json`, each key sealed in `connections/<id>.key`. An older
//! RMA rewrites `state.json` without the fields it does not know, so records
//! kept there would be lost by going back a version and forward again.
//!
//! The older per-App endpoints (`ModelEndpoint`) are now a view of these
//! records, for the routes and CLI commands that still speak it.

use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use super::{Store, StoreError};
use crate::connections::{
    APP_SOURCE, AppState, AppUse, Connection, ConnectionKind, ConnectionModel, ModelChoice,
    ModelDefaults, ModelType, PluginModels, WireFormat, validate_connection_id,
    validate_connection_name,
};
use crate::events::EventPayload;
use crate::ids::SessionId;
use crate::model::{
    EndpointAuthKind, EndpointSecret, ModelEndpoint, Session, normalize_endpoint_base_url,
    normalize_endpoint_models_path, validate_endpoint_harness, validate_endpoint_name,
    validate_model_id,
};

/// The Apps the older endpoint routes know, in the order one is chosen for a
/// connection that is on for several.
const ENDPOINT_APPS: [&str; 3] = ["claude", "codex", "grok"];

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct ConnectionsFile {
    #[serde(default)]
    connections: BTreeMap<String, Connection>,
    #[serde(default)]
    model_defaults: ModelDefaults,
}

impl ConnectionsFile {
    fn path(dir: &Path) -> PathBuf {
        dir.join("connections.json")
    }

    /// A file that does not parse moves aside, as `state.json` does, and the
    /// daemon still starts.
    pub(super) fn load(dir: &Path) -> Result<Self, StoreError> {
        let path = Self::path(dir);
        let raw = match fs::read(&path) {
            Ok(raw) => raw,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e.into()),
        };
        match serde_json::from_slice(&raw) {
            Ok(file) => Ok(file),
            Err(e) => {
                let bad = dir.join(format!("connections.json.bad-{}", crate::now_ms()));
                fs::rename(&path, &bad)?;
                eprintln!(
                    "warning: connections.json was corrupt ({e}); it is quarantined at {}",
                    bad.display()
                );
                Ok(Self::default())
            }
        }
    }

    /// One default per App: `id` keeps the ones it has, the others lose them.
    fn settle_defaults(&mut self, id: &str) {
        let Some(chosen) = self.connections.get(id) else {
            return;
        };
        let apps: Vec<String> = chosen
            .apps
            .iter()
            .filter(|(_, used)| used.is_default)
            .map(|(app, _)| app.clone())
            .collect();
        for other in self.connections.values_mut().filter(|c| c.id != id) {
            for app in &apps {
                if let Some(used) = other.apps.get_mut(app) {
                    used.is_default = false;
                }
            }
        }
    }
}

/// The key's file name. Only lowercase letters, digits and dashes stand for
/// themselves: file systems that ignore case would otherwise mix two ids up,
/// and an id saved by an older RMA may hold anything.
fn key_file_name(id: &str) -> String {
    let mut name = String::with_capacity(id.len() + 4);
    for byte in id.bytes() {
        if byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-' {
            name.push(char::from(byte));
        } else {
            name.push_str(&format!("_{byte:02x}"));
        }
    }
    name.push_str(".key");
    name
}

/// The address as it is stored. A slash at the end is kept: a check found the
/// server without `/v1` (see [`crate::address::ApiRoot::to_saved`]).
fn saved_address(base: &str) -> Result<String, StoreError> {
    let clean = normalize_endpoint_base_url(base).map_err(StoreError::Conflict)?;
    Ok(if base.ends_with('/') {
        format!("{clean}/")
    } else {
        clean
    })
}

/// The formats an endpoint saved for one App must speak to have worked there.
fn endpoint_formats(app: &str) -> Vec<WireFormat> {
    if app == "claude" {
        vec![WireFormat::Messages]
    } else {
        Vec::new()
    }
}

fn unlisted_model(id: &str) -> ConnectionModel {
    ConnectionModel {
        id: id.to_string(),
        name: id.to_string(),
        model_type: ModelType::Chat,
        context: None,
        tools: None,
        images: None,
        reasoning_efforts: Vec::new(),
        tested: false,
    }
}

/// The connection an older endpoint record becomes: on for its own App only,
/// so an old key reaches no App the user did not give it to.
fn from_endpoint(entry: &ModelEndpoint) -> Connection {
    Connection {
        id: entry.id.clone(),
        name: entry.name.clone(),
        kind: ConnectionKind::Server,
        base_url: Some(entry.base_url.clone()),
        models_path: entry.models_path.clone(),
        default_model: entry.default_model.clone(),
        auth_kind: entry.auth_kind,
        has_key: entry.key.as_ref().is_some_and(|key| !key.is_empty()),
        account_id: None,
        account_label: None,
        enabled: entry.enabled,
        formats: endpoint_formats(&entry.harness),
        models: entry
            .default_model
            .as_deref()
            .map(unlisted_model)
            .into_iter()
            .collect(),
        apps: BTreeMap::from([(
            entry.harness.clone(),
            AppUse {
                enabled: true,
                is_default: entry.enabled && entry.is_default,
                state: AppState::Untested,
                reason: None,
            },
        )]),
        last_check: None,
        tool_formats: Vec::new(),
        address_from_peer: false,
        created_at: entry.created_at,
        updated_at: entry.updated_at,
    }
}

/// The App an older client sees a connection under.
fn endpoint_app(connection: &Connection) -> Option<&'static str> {
    let listed = |on: bool| {
        ENDPOINT_APPS.into_iter().find(|app| {
            connection
                .apps
                .get(*app)
                .is_some_and(|used| used.enabled || !on)
        })
    };
    listed(true).or_else(|| listed(false))
}

/// A connection as one App's endpoint. None for ChatGPT, which has no address
/// to hand out, and for an App the connection does not list.
fn as_endpoint(
    connection: &Connection,
    app: &str,
    key: Option<EndpointSecret>,
) -> Option<ModelEndpoint> {
    if connection.kind != ConnectionKind::Server || !connection.apps.contains_key(app) {
        return None;
    }
    Some(ModelEndpoint {
        id: connection.id.clone(),
        harness: app.to_string(),
        name: connection.name.clone(),
        base_url: connection.base_url.clone()?,
        models_path: connection.models_path.clone(),
        default_model: connection.default_model.clone(),
        auth_kind: connection.auth_kind,
        key,
        enabled: connection.is_on_for(app),
        is_default: connection.is_default_for(app),
        created_at: connection.created_at,
        updated_at: connection.updated_at,
    })
}

impl Store {
    // ---- connections ----

    pub fn connections(&self) -> Vec<&Connection> {
        self.connections.connections.values().collect()
    }

    pub fn connection(&self, id: &str) -> Result<&Connection, StoreError> {
        self.connections
            .connections
            .get(id)
            .ok_or_else(|| StoreError::NotFound(format!("model connection {id}")))
    }

    /// The saved key, only for running or checking the connection. None when
    /// it has none.
    pub fn connection_key(&self, id: &str) -> Result<Option<EndpointSecret>, StoreError> {
        let connection = self.connection(id)?;
        if !connection.has_key {
            return Ok(None);
        }
        // A key that could not move out of state.json yet still works.
        let waiting = self.state.model_endpoints.get(id);
        if let Some(key) = waiting.and_then(|entry| entry.key.clone()) {
            return Ok(Some(key));
        }
        fs::read(self.key_path(id))
            .ok()
            .and_then(|sealed| crate::protected::open(&sealed).ok())
            .and_then(|raw| String::from_utf8(raw).ok())
            .map(|key| Some(EndpointSecret::new(key)))
            .ok_or_else(|| {
                StoreError::Conflict(format!(
                    "the saved key for '{}' can't be read - enter it again",
                    connection.name
                ))
            })
    }

    /// Create or replace a connection. `key` None keeps the saved one. The
    /// record and its key change together: a failure leaves both as they were.
    pub fn put_connection(
        &mut self,
        mut connection: Connection,
        key: Option<EndpointSecret>,
    ) -> Result<Connection, StoreError> {
        validate_connection_name(&connection.name).map_err(StoreError::Conflict)?;
        connection.name = connection.name.trim().to_string();
        let known = self.connections.connections.get(&connection.id);
        if known.is_none() {
            validate_connection_id(&connection.id).map_err(StoreError::Conflict)?;
        }
        // Two endpoints of different Apps could share a name, so the check is
        // for a new name only: such a pair must still be able to change.
        let renamed = known.is_none_or(|old| !old.name.eq_ignore_ascii_case(&connection.name));
        // ChatGPT accounts share one name and are told apart by their label.
        let plan = |entry: &Connection| entry.kind == ConnectionKind::Chatgpt;
        let taken = self.connections.connections.values().any(|other| {
            other.id != connection.id
                && other.name.eq_ignore_ascii_case(&connection.name)
                && !(plan(other) && plan(&connection))
        });
        if renamed && taken {
            return Err(StoreError::Conflict(format!(
                "a connection named '{}' already exists",
                connection.name
            )));
        }
        self.write_connection(connection, key)
    }

    /// Records whether the connection's address waits for a test on this
    /// computer, because another device entered it.
    pub fn hold_address(&mut self, id: &str, held: bool) -> Result<(), StoreError> {
        if self.connection(id)?.address_from_peer == held {
            return Ok(());
        }
        let mut next = self.connections.clone();
        if let Some(connection) = next.connections.get_mut(id) {
            connection.address_from_peer = held;
        }
        self.save_connections(next)
    }

    fn write_connection(
        &mut self,
        mut connection: Connection,
        key: Option<EndpointSecret>,
    ) -> Result<Connection, StoreError> {
        match connection.kind {
            ConnectionKind::Server => {
                let base = connection.base_url.as_deref().unwrap_or_default();
                connection.base_url = Some(saved_address(base)?);
            }
            ConnectionKind::Chatgpt => {
                connection.base_url = None;
                connection.auth_kind = EndpointAuthKind::None;
                if connection.apps.values().any(|used| used.is_default) {
                    return Err(StoreError::Conflict(
                        "a ChatGPT connection can't be an App's default".to_string(),
                    ));
                }
            }
        }
        connection.models_path = connection
            .models_path
            .as_deref()
            .map(normalize_endpoint_models_path)
            .transpose()
            .map_err(StoreError::Conflict)?;
        if let Some(model) = connection.default_model.as_mut() {
            validate_model_id(model).map_err(StoreError::Conflict)?;
            *model = model.trim().to_string();
        }
        for model in &connection.models {
            validate_model_id(&model.id).map_err(StoreError::Conflict)?;
        }
        let known = self.connections.connections.get(&connection.id);
        if connection.auth_kind == EndpointAuthKind::None {
            if key.as_ref().is_some_and(|key| !key.is_empty()) {
                return Err(StoreError::Conflict(format!(
                    "'{}' takes no key - remove its key",
                    connection.name
                )));
            }
            connection.has_key = false;
        } else {
            connection.has_key = match &key {
                Some(key) => !key.is_empty(),
                None => known.is_some_and(|old| old.has_key),
            };
            if !connection.has_key {
                return Err(StoreError::Conflict(format!(
                    "'{}' needs a key",
                    connection.name
                )));
            }
        }
        // What is off is nobody's default.
        for used in connection.apps.values_mut() {
            used.is_default &= connection.enabled && used.enabled;
        }
        let now = crate::now_ms();
        connection.created_at = match known {
            Some(old) => old.created_at,
            None if connection.created_at == 0 => now,
            None => connection.created_at,
        };
        connection.updated_at = now;

        let mut next = self.connections.clone();
        next.connections
            .insert(connection.id.clone(), connection.clone());
        next.settle_defaults(&connection.id);

        let path = self.key_path(&connection.id);
        let new_key = key.filter(|_| connection.has_key);
        if let Some(key) = &new_key {
            let before = fs::read(&path).ok();
            self.write_key(&connection.id, key)?;
            if let Err(e) = self.save_connections(next) {
                // The old address must not end up with the new key.
                let _ = match before {
                    Some(sealed) => crate::fsx::write_private(&path, &sealed),
                    None => fs::remove_file(&path),
                };
                return Err(e);
            }
        } else {
            self.save_connections(next)?;
        }
        if !connection.has_key {
            remove_if_there(&path)?;
        }
        if new_key.is_some() || !connection.has_key {
            self.forget_endpoint_record(&connection.id)?;
        }
        Ok(connection)
    }

    /// Remove a connection, its key, and every voice default that names it.
    /// Chats that use it keep its id and refuse to start until the user picks
    /// another source.
    pub fn remove_connection(&mut self, id: &str) -> Result<(), StoreError> {
        self.connection(id)?;
        // The key goes first, so a failure never leaves one nobody lists.
        self.forget_endpoint_record(id)?;
        remove_if_there(&self.key_path(id))?;
        let mut next = self.connections.clone();
        next.connections.remove(id);
        let names_it = |choice: &Option<ModelChoice>| {
            choice
                .as_ref()
                .is_some_and(|choice| choice.connection_id == id)
        };
        let defaults = &mut next.model_defaults;
        if names_it(&defaults.speech_to_text) {
            defaults.speech_to_text = None;
        }
        if names_it(&defaults.text_to_speech) {
            defaults.text_to_speech = None;
        }
        for models in defaults.plugins.values_mut() {
            if names_it(&models.speech_to_text) {
                models.speech_to_text = None;
            }
            if names_it(&models.text_to_speech) {
                models.text_to_speech = None;
            }
        }
        defaults
            .plugins
            .retain(|_, models| *models != PluginModels::default());
        self.save_connections(next)
    }

    /// The connection a new chat of `app` starts on. `source` is a connection
    /// id, [`APP_SOURCE`] for the App's own provider, or None for the App's
    /// default. None out means the App's own.
    pub fn resolve_connection(
        &self,
        app: &str,
        source: Option<&str>,
    ) -> Result<Option<Connection>, StoreError> {
        let id = match source {
            Some(APP_SOURCE) => return Ok(None),
            Some(id) => id,
            None => {
                return Ok(self
                    .connections
                    .connections
                    .values()
                    .find(|connection| connection.is_default_for(app))
                    .cloned());
            }
        };
        let connection = self.connection(id)?;
        if !connection.enabled {
            return Err(StoreError::Conflict(format!(
                "'{}' is turned off in Models",
                connection.name
            )));
        }
        if !connection.is_on_for(app) {
            return Err(StoreError::Conflict(format!(
                "'{}' is turned off for this App in Models",
                connection.name
            )));
        }
        Ok(Some(connection.clone()))
    }

    /// The connection a stored chat runs on. Unlike a new chat, one that names
    /// none is on the App's own provider, whatever the default is now.
    pub fn chat_connection(&self, session: &Session) -> Result<Option<Connection>, StoreError> {
        let source = session.endpoint_id.as_deref().unwrap_or(APP_SOURCE);
        self.resolve_connection(&session.harness, Some(source))
    }

    /// Set a chat's source, and with it the model when one is given. None and
    /// [`APP_SOURCE`] both mean the App's own provider.
    pub fn set_session_source(
        &mut self,
        id: &SessionId,
        source: Option<&str>,
        model: Option<&str>,
    ) -> Result<Session, StoreError> {
        let harness = self.session(id)?.harness.clone();
        let resolved = self.resolve_connection(&harness, Some(source.unwrap_or(APP_SOURCE)))?;
        let model = model.map(str::trim).filter(|model| !model.is_empty());
        if let Some(model) = model {
            validate_model_id(model).map_err(StoreError::Conflict)?;
        }
        let voice = resolved
            .as_ref()
            .zip(model)
            .is_some_and(|(connection, model)| {
                let mut models = connection.models.iter();
                models.any(|known| known.id == model && known.model_type != ModelType::Chat)
            });
        if voice {
            return Err(StoreError::Conflict(
                "that is a voice model - choose a chat model".to_string(),
            ));
        }
        let session = self
            .state
            .sessions
            .get_mut(id)
            .ok_or_else(|| StoreError::NotFound(format!("session {id}")))?;
        // One source's model means nothing to another. A move that names none
        // keeps a model the new source could have, since an older client sets
        // the model on its own.
        let lists = |connection: &Connection, id: &str| {
            connection.models.iter().any(|model| model.id == id)
        };
        let current = session.model.as_deref().unwrap_or_default();
        let left = session
            .endpoint_id
            .as_ref()
            .and_then(|id| self.connections.connections.get(id));
        match (&resolved, model) {
            (_, Some(model)) => session.model = Some(model.to_string()),
            (Some(to), None) if !lists(to, current) => {
                if let Some(first) = to.first_chat_model() {
                    session.model = Some(first.to_string());
                }
            }
            (None, None) if left.is_some_and(|left| lists(left, current)) => session.model = None,
            _ => {}
        }
        session.endpoint_id = resolved.map(|connection| connection.id);
        session.updated_at = crate::now_ms();
        let updated = session.clone();
        self.persist()?;
        Ok(updated)
    }

    // ---- voice defaults ----

    pub fn model_defaults(&self) -> &ModelDefaults {
        &self.connections.model_defaults
    }

    /// Choose the machine's voice model of one kind, or one plugin's own.
    /// None clears the choice.
    pub fn set_model_default(
        &mut self,
        kind: ModelType,
        plugin: Option<&str>,
        choice: Option<ModelChoice>,
    ) -> Result<ModelDefaults, StoreError> {
        if kind == ModelType::Chat {
            return Err(StoreError::Conflict(
                "only voice models have a default here".to_string(),
            ));
        }
        if let Some(choice) = &choice {
            self.voice_connection(kind, choice)?;
        }
        let mut next = self.connections.clone();
        let defaults = &mut next.model_defaults;
        match plugin {
            Some(plugin) => {
                let models = defaults.plugins.entry(plugin.to_string()).or_default();
                if kind == ModelType::SpeechToText {
                    models.speech_to_text = choice;
                } else {
                    models.text_to_speech = choice;
                }
                if *models == PluginModels::default() {
                    defaults.plugins.remove(plugin);
                }
            }
            None if kind == ModelType::SpeechToText => defaults.speech_to_text = choice,
            None => defaults.text_to_speech = choice,
        }
        self.save_connections(next)?;
        Ok(self.connections.model_defaults.clone())
    }

    /// The connection and model that answer a voice request: the plugin's own
    /// choice, otherwise the machine's. None when nothing is chosen. A choice
    /// that stopped working is an error, never a quiet switch to another.
    pub fn resolve_model_default(
        &self,
        kind: ModelType,
        plugin: Option<&str>,
    ) -> Result<Option<(Connection, String)>, StoreError> {
        let defaults = &self.connections.model_defaults;
        let own = plugin.and_then(|plugin| defaults.plugins.get(plugin));
        let choice = match kind {
            ModelType::Chat => None,
            ModelType::SpeechToText => own
                .and_then(|models| models.speech_to_text.as_ref())
                .or(defaults.speech_to_text.as_ref()),
            ModelType::TextToSpeech => own
                .and_then(|models| models.text_to_speech.as_ref())
                .or(defaults.text_to_speech.as_ref()),
        };
        choice
            .map(|choice| {
                let connection = self.voice_connection(kind, choice)?;
                Ok((connection.clone(), choice.model.clone()))
            })
            .transpose()
    }

    fn voice_connection(
        &self,
        kind: ModelType,
        choice: &ModelChoice,
    ) -> Result<&Connection, StoreError> {
        let connection = self.connection(&choice.connection_id)?;
        if !connection.enabled {
            return Err(StoreError::Conflict(format!(
                "'{}' is turned off in Models",
                connection.name
            )));
        }
        let listed = connection
            .models
            .iter()
            .any(|model| model.id == choice.model && model.model_type == kind);
        if connection.kind == ConnectionKind::Chatgpt || !listed {
            return Err(StoreError::Conflict(format!(
                "'{}' has no voice model '{}' for this",
                connection.name, choice.model
            )));
        }
        Ok(connection)
    }

    // ---- the older per-App endpoints, on top of connections ----

    pub fn model_endpoints(&self, harness: Option<&str>) -> Vec<ModelEndpoint> {
        self.connections
            .connections
            .values()
            .filter_map(|connection| {
                let app = harness.or_else(|| endpoint_app(connection))?;
                as_endpoint(connection, app, self.readable_key(&connection.id))
            })
            .collect()
    }

    pub fn model_endpoint(&self, id: &str) -> Result<ModelEndpoint, StoreError> {
        let missing = || StoreError::NotFound(format!("model endpoint {id}"));
        let connection = self.connections.connections.get(id).ok_or_else(missing)?;
        endpoint_app(connection)
            .and_then(|app| as_endpoint(connection, app, self.readable_key(id)))
            .ok_or_else(missing)
    }

    pub fn default_model_endpoint(&self, harness: &str) -> Option<ModelEndpoint> {
        let connection = self.resolve_connection(harness, None).ok()??;
        as_endpoint(&connection, harness, self.readable_key(&connection.id))
    }

    /// [`Store::resolve_connection`] as an endpoint with its key.
    pub fn resolve_model_endpoint(
        &self,
        harness: &str,
        endpoint_id: Option<&str>,
    ) -> Result<Option<ModelEndpoint>, StoreError> {
        let Some(connection) = self.resolve_connection(harness, endpoint_id)? else {
            return Ok(None);
        };
        let key = self.connection_key(&connection.id)?;
        as_endpoint(&connection, harness, key)
            .map(Some)
            .ok_or_else(|| {
                StoreError::Conflict(format!(
                    "'{}' can't be used in this App yet",
                    connection.name
                ))
            })
    }

    /// Create or replace a connection from an endpoint record. What the record
    /// does not know (the connection's other Apps, what its server answered)
    /// stays, unless the address changed.
    pub fn put_model_endpoint(
        &mut self,
        mut entry: ModelEndpoint,
    ) -> Result<ModelEndpoint, StoreError> {
        if entry.id.trim().is_empty() {
            return Err(StoreError::Conflict(
                "a model endpoint needs an id".to_string(),
            ));
        }
        validate_endpoint_harness(&entry.harness).map_err(StoreError::Conflict)?;
        validate_endpoint_name(&entry.name).map_err(StoreError::Conflict)?;
        entry.name = entry.name.trim().to_string();
        // Sent back as it was listed, the address is the one RMA found to work.
        let listed = self.connections.connections.get(&entry.id);
        if listed.and_then(|old| old.base_url.as_deref()) != Some(entry.base_url.as_str()) {
            entry.base_url =
                normalize_endpoint_base_url(&entry.base_url).map_err(StoreError::Conflict)?;
        }
        if let Some(model) = entry.default_model.as_deref() {
            validate_model_id(model).map_err(StoreError::Conflict)?;
            entry.default_model = Some(model.trim().to_string());
        }
        let duplicate = self.connections.connections.values().any(|other| {
            other.id != entry.id
                && other.apps.contains_key(&entry.harness)
                && other.name.eq_ignore_ascii_case(&entry.name)
        });
        if duplicate {
            return Err(StoreError::Conflict(format!(
                "a {} endpoint named '{}' already exists",
                entry.harness, entry.name
            )));
        }
        let app = entry.harness.clone();
        let connection = match self.connections.connections.get(&entry.id) {
            None => {
                validate_connection_id(&entry.id).map_err(StoreError::Conflict)?;
                from_endpoint(&entry)
            }
            Some(old) if old.kind != ConnectionKind::Server => {
                return Err(StoreError::Conflict(format!(
                    "'{}' is not a server",
                    old.name
                )));
            }
            Some(old) => {
                let mut next = old.clone();
                if next.base_url.as_deref() != Some(entry.base_url.as_str()) {
                    next.formats.clear();
                    next.tool_formats.clear();
                    next.models.clear();
                    next.last_check = None;
                    for used in next.apps.values_mut() {
                        used.state = AppState::Untested;
                        used.reason = None;
                    }
                }
                if let Some(before) = endpoint_app(&next).filter(|before| *before != app) {
                    if !next.apps.contains_key(&app) {
                        next.apps.remove(before);
                    }
                }
                for format in endpoint_formats(&app) {
                    if !next.formats.contains(&format) {
                        next.formats.push(format);
                    }
                }
                if let Some(model) = entry.default_model.as_deref() {
                    if !next.models.iter().any(|known| known.id == model) {
                        next.models.push(unlisted_model(model));
                    }
                }
                let used = next.apps.entry(app.clone()).or_insert_with(|| AppUse {
                    enabled: true,
                    ..AppUse::default()
                });
                used.enabled |= entry.enabled;
                used.is_default = entry.is_default;
                next.enabled = entry.enabled;
                next.name = entry.name;
                next.base_url = Some(entry.base_url);
                next.models_path = entry.models_path;
                next.default_model = entry.default_model;
                next.auth_kind = entry.auth_kind;
                next
            }
        };
        // The record always carries its key, so none given is none saved.
        let key = match entry.auth_kind {
            EndpointAuthKind::None => entry.key,
            _ => Some(
                entry
                    .key
                    .unwrap_or_else(|| EndpointSecret::new(String::new())),
            ),
        };
        let saved = self.write_connection(connection, key.clone())?;
        as_endpoint(&saved, &app, key)
            .ok_or_else(|| StoreError::NotFound(format!("model endpoint {}", saved.id)))
    }

    pub fn remove_model_endpoint(&mut self, id: &str) -> Result<(), StoreError> {
        self.model_endpoint(id)?;
        self.remove_connection(id)
    }

    pub fn set_model_endpoint_enabled(
        &mut self,
        id: &str,
        enabled: bool,
    ) -> Result<ModelEndpoint, StoreError> {
        let app = self.model_endpoint(id)?.harness;
        let mut connection = self.connection(id)?.clone();
        connection.enabled = enabled;
        if enabled {
            connection.apps.entry(app).or_default().enabled = true;
        }
        self.write_connection(connection, None)?;
        self.model_endpoint(id)
    }

    pub fn set_model_endpoint_default(
        &mut self,
        harness: &str,
        id: Option<&str>,
    ) -> Result<Option<ModelEndpoint>, StoreError> {
        validate_endpoint_harness(harness).map_err(StoreError::Conflict)?;
        if let Some(id) = id {
            self.model_endpoint(id)?;
            // Refuses one that is off, or off for this App.
            let Some(mut connection) = self.resolve_connection(harness, Some(id))? else {
                return Err(StoreError::NotFound(format!("model endpoint {id}")));
            };
            connection
                .apps
                .entry(harness.to_string())
                .or_default()
                .is_default = true;
            self.write_connection(connection, None)?;
            return Ok(self.default_model_endpoint(harness));
        }
        let mut next = self.connections.clone();
        let mut changed = false;
        for connection in next.connections.values_mut() {
            if let Some(used) = connection.apps.get_mut(harness) {
                changed |= used.is_default;
                used.is_default = false;
            }
        }
        if changed {
            self.save_connections(next)?;
        }
        Ok(None)
    }

    /// Point a stopped chat at another endpoint, or with none at the App's own
    /// provider.
    pub fn set_session_endpoint(
        &mut self,
        id: &SessionId,
        endpoint_id: Option<&str>,
    ) -> Result<Session, StoreError> {
        self.set_session_source(id, endpoint_id, None)
    }

    // ---- moving over ----

    /// Turn the endpoints an older RMA kept in `state.json` into connections
    /// with the same ids, move their keys to protected storage, and fix once
    /// what the chats that name no source run on.
    ///
    /// Every step can be repeated: a record leaves `state.json` only after its
    /// connection and key are on disk, so an interrupted move starts again.
    pub(super) fn migrate_model_endpoints(&mut self) -> Result<bool, StoreError> {
        let entries: Vec<ModelEndpoint> = self.state.model_endpoints.values().cloned().collect();
        let mut changed = false;
        if !self.state.chat_sources_pinned {
            // Only Claude Code ever ran an endpoint. A default for another App
            // just stopped its chats from starting, so it pins nothing.
            let default = entries
                .iter()
                .find(|entry| entry.harness == "claude" && entry.enabled && entry.is_default);
            if let Some(entry) = default {
                self.pin_chats(&entry.harness, &entry.id)?;
            }
            self.state.chat_sources_pinned = true;
            changed = true;
        }
        if entries.is_empty() {
            return Ok(changed);
        }

        let mut next = self.connections.clone();
        let mut moved = Vec::new();
        for entry in &entries {
            let known = next.connections.contains_key(&entry.id);
            if !known {
                let mut connection = from_endpoint(entry);
                let defaulted = next
                    .connections
                    .values()
                    .any(|other| other.is_default_for(&entry.harness));
                let works = entry.harness == "claude";
                connection.enabled &= works;
                if let Some(used) = connection.apps.get_mut(&entry.harness) {
                    used.is_default &= works && !defaulted;
                }
                next.connections.insert(entry.id.clone(), connection);
            }
            match &entry.key {
                // A key already moved may have been replaced since.
                Some(key) if !key.is_empty() && !(known && self.key_path(&entry.id).exists()) => {
                    match self.write_key(&entry.id, key) {
                        Ok(()) => moved.push(entry.id.clone()),
                        Err(e) => eprintln!(
                            "warning: the key of model connection {} stays in state.json until it can be protected: {e}",
                            entry.id
                        ),
                    }
                }
                _ => moved.push(entry.id.clone()),
            }
        }
        if let Err(e) = self.save_connections(next.clone()) {
            eprintln!("warning: model connections could not be saved, trying again next time: {e}");
            self.connections = next;
            return Ok(changed);
        }
        for id in &moved {
            self.state.model_endpoints.remove(id);
        }
        self.forget_keys_in_backups();
        Ok(changed || !moved.is_empty())
    }

    /// Chats run elsewhere belong to that device. A synced one records the
    /// change so the user's other devices learn of it.
    fn pin_chats(&mut self, app: &str, id: &str) -> Result<(), StoreError> {
        let unpinned: Vec<Session> = self
            .state
            .sessions
            .values()
            .filter(|session| {
                session.harness == app
                    && session.endpoint_id.is_none()
                    && session.app_account_id.is_none()
                    && self.executes_here(session)
            })
            .cloned()
            .collect();
        for mut session in unpinned {
            session.endpoint_id = Some(id.to_string());
            if session.executor.is_some() {
                self.append(session.id, EventPayload::SessionUpdated { session })?;
            } else {
                self.state.sessions.insert(session.id, session);
            }
        }
        Ok(())
    }

    // ---- files ----

    fn save_connections(&mut self, next: ConnectionsFile) -> Result<(), StoreError> {
        let json =
            serde_json::to_vec_pretty(&next).map_err(|e| StoreError::BadState(e.to_string()))?;
        crate::fsx::write_private(&ConnectionsFile::path(&self.dir), &json)?;
        self.connections = next;
        Ok(())
    }

    /// Keep a copy of the records beside the `state.json` backup. Keys are not
    /// in it.
    pub(super) fn backup_connections(&self) -> Result<(), StoreError> {
        let json = serde_json::to_vec_pretty(&self.connections)
            .map_err(|e| StoreError::BadState(e.to_string()))?;
        crate::fsx::write_private(&self.dir.join("connections.json.bak"), &json)?;
        Ok(())
    }

    /// Take the keys that are sealed now out of the copies of `state.json` that
    /// were made while it still held them.
    fn forget_keys_in_backups(&self) {
        let Ok(files) = fs::read_dir(&self.dir) else {
            return;
        };
        for file in files.flatten() {
            let name = file.file_name();
            if !name.to_string_lossy().starts_with("state.json.bak") {
                continue;
            }
            let path = file.path();
            let cleaned = fs::read(&path).and_then(|raw| {
                // One that does not parse is no copy RMA could use or clean.
                let mut state = serde_json::from_slice(&raw).unwrap_or_default();
                let waiting = |id: &str| self.state.model_endpoints.contains_key(id);
                if !drop_keys(&mut state, waiting) {
                    return Ok(());
                }
                let json = serde_json::to_vec_pretty(&state)?;
                crate::fsx::write_private(&path, &json)
            });
            if let Err(e) = cleaned {
                eprintln!(
                    "warning: {} may still hold a model key in plain text: {e}",
                    path.display()
                );
            }
        }
    }

    fn key_path(&self, id: &str) -> PathBuf {
        self.dir.join("connections").join(key_file_name(id))
    }

    fn write_key(&self, id: &str, key: &EndpointSecret) -> Result<(), StoreError> {
        let sealed = crate::protected::seal(key.expose_secret().as_bytes())
            .map_err(|e| StoreError::Io(std::io::Error::other(e)))?;
        crate::fsx::create_private_dir(&self.dir.join("connections"))?;
        crate::fsx::write_private(&self.key_path(id), &sealed)?;
        Ok(())
    }

    /// The key for a listing, where one that cannot be read counts as missing.
    fn readable_key(&self, id: &str) -> Option<EndpointSecret> {
        self.connection_key(id).ok().flatten()
    }

    /// Drop the older record a key could not leave earlier, or the next start
    /// would bring it back.
    fn forget_endpoint_record(&mut self, id: &str) -> Result<(), StoreError> {
        if self.state.model_endpoints.remove(id).is_some() {
            self.persist()?;
        }
        Ok(())
    }
}

/// Remove the endpoint keys from a `state.json` value, except those `keep`
/// names. Whether there were any.
pub(super) fn drop_keys(state: &mut serde_json::Value, keep: impl Fn(&str) -> bool) -> bool {
    let Some(entries) = state
        .get_mut("model_endpoints")
        .and_then(serde_json::Value::as_object_mut)
    else {
        return false;
    };
    let mut dropped = false;
    for (id, entry) in entries {
        if !keep(id) {
            let fields = entry.as_object_mut();
            dropped |= fields.is_some_and(|fields| fields.remove("key").is_some());
        }
    }
    dropped
}

fn remove_if_there(path: &Path) -> Result<(), StoreError> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests;

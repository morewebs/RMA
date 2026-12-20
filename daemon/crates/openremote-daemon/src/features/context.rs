//! What a feature is given when it mounts: its own folder under the data
//! dir, its own corner of the encrypted secret store, and the console's
//! `data_changed` signal. Nothing else of the daemon leaks through here, so
//! a feature's reach is easy to review.

use std::fmt;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use openremote_core::fsx;

use crate::bots::secrets::{SecretError, SecretRedactor, SecretStore};

/// Sends one `data_changed` invalidation (coalesced at 1 Hz on `GET /stream`)
/// and advances the workspace revision, exactly as
/// [`crate::app::App::notify_data_changed`] does.
pub type DataChangedFn = Arc<dyn Fn(&'static str, Option<String>) + Send + Sync>;

/// The shared pieces every feature's context is cut from. Built once in
/// `App::assemble`.
#[derive(Clone)]
pub struct HubParts {
    /// The daemon's data dir (`~/.openremote`). Features only see their own
    /// `features/<id>/` folder inside it.
    pub data_dir: PathBuf,
    /// The Bots' encrypted secret store: the same instance, so its in-process
    /// lock covers every writer of `bots-secrets.json`.
    pub secrets: Arc<dyn SecretStore>,
    /// Keeps stored secret values out of logged and relayed text.
    pub redactor: Arc<SecretRedactor>,
    pub notify: DataChangedFn,
}

/// One feature's view of the daemon.
#[derive(Clone)]
pub struct FeatureContext {
    id: &'static str,
    dir: PathBuf,
    secrets: FeatureSecrets,
    notify: DataChangedFn,
}

impl fmt::Debug for FeatureContext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FeatureContext")
            .field("id", &self.id)
            .field("dir", &self.dir)
            .finish_non_exhaustive()
    }
}

impl FeatureContext {
    pub(crate) fn new(id: &'static str, parts: &HubParts) -> Self {
        Self {
            id,
            dir: parts.data_dir.join(super::FEATURES_DIR).join(id),
            secrets: FeatureSecrets {
                feature: id,
                store: Arc::clone(&parts.secrets),
                redactor: Arc::clone(&parts.redactor),
            },
            notify: Arc::clone(&parts.notify),
        }
    }

    /// The feature's id, as registered in the hub.
    pub fn id(&self) -> &'static str {
        self.id
    }

    /// `<data_dir>/features/<id>`. Not created until something is written
    /// (or [`Self::ensure_dir`] is called), so an unused feature leaves no
    /// trace on disk.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Creates the feature's folder, readable only by this user.
    pub fn ensure_dir(&self) -> io::Result<&Path> {
        fsx::create_private_dir(&self.dir)?;
        Ok(&self.dir)
    }

    /// A path inside the feature's folder. `rel` is one or more plain names
    /// joined by `/` (letters, digits, `.`, `_`, `-`); anything that could
    /// leave the folder is refused.
    pub fn path(&self, rel: &str) -> io::Result<PathBuf> {
        let rel = checked_rel(rel)?;
        Ok(self.dir.join(rel))
    }

    /// Creates a private folder inside the feature's folder and returns it.
    pub fn create_private_dir(&self, rel: &str) -> io::Result<PathBuf> {
        let path = self.path(rel)?;
        fsx::create_private_dir(&self.dir)?;
        fsx::create_private_dir(&path)?;
        Ok(path)
    }

    /// Writes a file inside the feature's folder atomically, readable only by
    /// this user, creating the folders on the way.
    pub fn write_private(&self, rel: &str, bytes: &[u8]) -> io::Result<()> {
        let path = self.path(rel)?;
        fsx::create_private_dir(&self.dir)?;
        if let Some(parent) = path.parent() {
            fsx::create_private_dir(parent)?;
        }
        fsx::write_private(&path, bytes)
    }

    /// Reads a file inside the feature's folder; `None` when it is not there.
    pub fn read(&self, rel: &str) -> io::Result<Option<Vec<u8>>> {
        match std::fs::read(self.path(rel)?) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(err),
        }
    }

    /// The feature's secrets: stored encrypted, never returned over HTTP.
    pub fn secrets(&self) -> &FeatureSecrets {
        &self.secrets
    }

    /// Tells open consoles that this feature's data changed. `kind` names what
    /// changed (start it with the feature id, for example `"pulse"` or
    /// `"pulse.alerts"`); `id` optionally names the one item.
    pub fn notify_data_changed(&self, kind: &'static str, id: Option<String>) {
        (self.notify)(kind, id);
    }
}

fn checked_rel(rel: &str) -> io::Result<&Path> {
    let refuse = || {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("'{rel}' is not a plain path inside the feature's folder"),
        )
    };
    if rel.is_empty() || rel.len() > 200 || rel.contains('\\') {
        return Err(refuse());
    }
    for part in rel.split('/') {
        let plain = !part.is_empty()
            && part != "."
            && part != ".."
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
        if !plain {
            return Err(refuse());
        }
    }
    let path = Path::new(rel);
    if !path.components().all(|c| matches!(c, Component::Normal(_))) {
        return Err(refuse());
    }
    Ok(path)
}

/// The prefix every feature secret's reference carries in the shared store.
pub const SECRET_REF_PREFIX: &str = "rma/features/";

/// A feature's own entries in the encrypted secret store
/// (`bots-secrets.json`, AES-256-GCM per entry, key in `vault.key` or
/// `OPENREMOTE_KEY_ENCRYPTION_KEY`). Each is filed under
/// `rma/features/<id>/<name>`, so one feature never reads another's.
///
/// Routes may say whether a secret is set; they never send its value.
/// [`FeatureSecret`] has no `Serialize`, and its `Debug` and `Display` print
/// a placeholder, so a value can't slip into a response or a log by accident.
#[derive(Clone)]
pub struct FeatureSecrets {
    feature: &'static str,
    store: Arc<dyn SecretStore>,
    redactor: Arc<SecretRedactor>,
}

impl fmt::Debug for FeatureSecrets {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FeatureSecrets")
            .field("feature", &self.feature)
            .finish_non_exhaustive()
    }
}

impl FeatureSecrets {
    fn key_ref(&self, name: &str) -> Result<String, SecretError> {
        let plain = !name.is_empty()
            && name.len() <= 64
            && name.bytes().all(|b| {
                b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-')
            });
        if !plain {
            return Err(SecretError::InvalidRef(format!(
                "secret name '{name}' may only hold 1 to 64 lowercase letters, digits, '.', '_' or '-'"
            )));
        }
        Ok(format!("{SECRET_REF_PREFIX}{}/{name}", self.feature))
    }

    /// Stores or replaces a secret. An empty value is refused (use
    /// [`Self::delete`]).
    pub fn set(&self, name: &str, value: &str) -> Result<(), SecretError> {
        let key_ref = self.key_ref(name)?;
        self.store.set_secret(&key_ref, value)?;
        self.redactor.register(value);
        Ok(())
    }

    /// Whether a secret is stored under `name`. Reads only the list of
    /// references, never a value.
    pub fn is_set(&self, name: &str) -> Result<bool, SecretError> {
        let key_ref = self.key_ref(name)?;
        Ok(self.store.list_refs()?.contains(&key_ref))
    }

    /// The names this feature has stored, sorted. Never values.
    pub fn names(&self) -> Result<Vec<String>, SecretError> {
        let prefix = format!("{SECRET_REF_PREFIX}{}/", self.feature);
        Ok(self
            .store
            .list_refs()?
            .into_iter()
            .filter_map(|r| r.strip_prefix(&prefix).map(str::to_string))
            .collect())
    }

    /// The stored value, for the daemon's own use (calling a service with
    /// it). Never put it in a response, a log line or an App's environment.
    pub fn get(&self, name: &str) -> Result<Option<FeatureSecret>, SecretError> {
        let key_ref = self.key_ref(name)?;
        Ok(self.store.get_secret(&key_ref)?.map(FeatureSecret))
    }

    /// Removes a secret; `true` when one was stored.
    pub fn delete(&self, name: &str) -> Result<bool, SecretError> {
        let key_ref = self.key_ref(name)?;
        if let Some(old) = self.store.get_secret(&key_ref).ok().flatten() {
            self.redactor.unregister(&old);
        }
        self.store.delete_secret(&key_ref)
    }
}

/// A secret value read from the store. Deliberately not `Serialize` and not
/// printable: call [`FeatureSecret::expose`] at the one place it is used.
pub struct FeatureSecret(String);

impl FeatureSecret {
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for FeatureSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("FeatureSecret(<hidden>)")
    }
}

impl fmt::Display for FeatureSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<hidden>")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bots::secrets::FileSecretStore;

    type Seen = Arc<std::sync::Mutex<Vec<(String, Option<String>)>>>;

    fn parts(dir: &Path) -> (HubParts, Seen) {
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        let parts = HubParts {
            data_dir: dir.to_path_buf(),
            secrets: Arc::new(FileSecretStore::in_data_dir(dir)),
            redactor: Arc::new(SecretRedactor::new()),
            notify: Arc::new(move |kind, id| {
                sink.lock().unwrap().push((kind.to_string(), id));
            }),
        };
        (parts, seen)
    }

    #[test]
    fn files_stay_inside_the_features_own_folder() {
        let tmp = tempfile::TempDir::new().unwrap();
        let (parts, _) = parts(tmp.path());
        let ctx = FeatureContext::new("pulse", &parts);
        assert_eq!(ctx.dir(), tmp.path().join("features").join("pulse"));
        assert!(
            !ctx.dir().exists(),
            "nothing on disk until something is written"
        );

        assert_eq!(ctx.read("state.json").unwrap(), None);
        ctx.write_private("state.json", b"{}").unwrap();
        assert_eq!(ctx.read("state.json").unwrap().as_deref(), Some(&b"{}"[..]));
        ctx.write_private("cache/day-1.json", b"[]").unwrap();
        assert!(ctx.dir().join("cache").join("day-1.json").is_file());
        let made = ctx.create_private_dir("logs").unwrap();
        assert!(made.is_dir());

        for bad in [
            "",
            "..",
            "../x",
            "a/../../x",
            "/etc/passwd",
            "C:/x",
            "a\\b",
            "a//b",
            "./a",
            "a b",
        ] {
            assert!(ctx.path(bad).is_err(), "{bad:?} must be refused");
            assert!(
                ctx.write_private(bad, b"x").is_err(),
                "{bad:?} must be refused"
            );
        }
    }

    #[test]
    fn secrets_are_scoped_per_feature_and_never_printed() {
        let tmp = tempfile::TempDir::new().unwrap();
        let (parts, _) = parts(tmp.path());
        let pulse = FeatureContext::new("pulse", &parts);
        let mail = FeatureContext::new("mail", &parts);

        assert!(!pulse.secrets().is_set("api-key").unwrap());
        pulse
            .secrets()
            .set("api-key", "sk-live-0123456789abcdef")
            .unwrap();
        assert!(pulse.secrets().is_set("api-key").unwrap());
        assert!(
            !mail.secrets().is_set("api-key").unwrap(),
            "another feature's secret"
        );
        assert!(mail.secrets().get("api-key").unwrap().is_none());
        assert_eq!(
            pulse.secrets().names().unwrap(),
            vec!["api-key".to_string()]
        );

        let value = pulse.secrets().get("api-key").unwrap().expect("stored");
        assert_eq!(value.expose(), "sk-live-0123456789abcdef");
        assert!(!format!("{value:?} {value}").contains("sk-live"));
        assert!(!format!("{:?}", pulse.secrets()).contains("sk-live"));
        assert_eq!(
            parts.redactor.redact("token sk-live-0123456789abcdef"),
            "token [REDACTED]"
        );

        // Filed under the feature's own prefix in the shared store, encrypted.
        let refs = parts.secrets.list_refs().unwrap();
        assert_eq!(refs, vec!["rma/features/pulse/api-key".to_string()]);
        let raw = std::fs::read_to_string(tmp.path().join("bots-secrets.json")).unwrap();
        assert!(!raw.contains("sk-live"));

        for bad in ["", "API", "a/b", "../x", &"x".repeat(65)] {
            assert!(
                pulse.secrets().set(bad, "v").is_err(),
                "{bad:?} must be refused"
            );
        }
        assert!(pulse.secrets().set("empty", "").is_err());

        assert!(pulse.secrets().delete("api-key").unwrap());
        assert!(!pulse.secrets().delete("api-key").unwrap());
        assert!(!pulse.secrets().is_set("api-key").unwrap());
    }

    #[test]
    fn notify_reaches_the_shared_signal() {
        let tmp = tempfile::TempDir::new().unwrap();
        let (parts, seen) = parts(tmp.path());
        let ctx = FeatureContext::new("pulse", &parts);
        ctx.notify_data_changed("pulse.alerts", Some("a1".into()));
        assert_eq!(
            seen.lock().unwrap().as_slice(),
            &[("pulse.alerts".to_string(), Some("a1".to_string()))]
        );
    }
}

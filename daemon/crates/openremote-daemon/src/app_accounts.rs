//! Machine-local App accounts, one store per App. The steady home keeps
//! transcripts and settings; a staged sign-in writes credentials in a separate
//! home until its provider identity has been checked. What differs between
//! Apps is in `apps`.

use std::collections::BTreeMap;
use std::fs;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime};

use openremote_core::fsx::{create_private_dir, write_private};
use openremote_harness::AccountLaunch;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub(crate) mod apps;
pub(crate) mod keys;
mod merge;
mod plan;
pub(crate) mod program;
pub(crate) mod setup;
use apps::{AccountApp, Custody, Identity, Status};
use keys::AccountKey;
pub(crate) use plan::PlanLease;
use program::Program;

const MAX_AUTH_BYTES: u64 = 128 * 1024;
const STALE_SIGN_IN_AGE: Duration = Duration::from_secs(60 * 60);
/// An App can say "signed out" for a moment while it renews its login.
const ASK_AGAIN: Duration = Duration::from_millis(if cfg!(test) { 20 } else { 2000 });
/// However long an App takes to sign out, the account is erased after this.
const SIGN_OUT_LIMIT: Duration = Duration::from_secs(60);

#[derive(Clone, Debug, Serialize)]
pub struct AppAccountView {
    pub id: String,
    pub label: String,
    pub status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auth_kind: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning: Option<&'static str>,
    /// Whether its login said whose it is, so that a reconnect can be
    /// checked. Left out when it never signed in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity_known: Option<bool>,
}

#[derive(Serialize, Deserialize)]
struct AccountRecord {
    label: String,
    provider_identity: Option<String>,
    connected: bool,
    /// It was signed in, by a login that did not say whose it is.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    nameless: bool,
    /// Where the person put this account. New accounts have none and go last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    position: Option<usize>,
    /// Deleted accounts keep their record and home: the chats they ran stay
    /// listed and readable, and can say which account they need.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    deleted: bool,
    /// The account's own folder may still hold a login that the App has to
    /// sign out. Kept until it did, a restart included.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    sign_out_due: bool,
    /// Someone began to sign in again in the account's own folder, and nobody
    /// has said yet who is signed in there now. Kept over a restart too.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    unsettled: bool,
}

impl AccountRecord {
    fn connect(&mut self, identity: Identity) {
        if let Identity::Known(identity) = identity {
            self.provider_identity = Some(identity);
        }
        self.connected = true;
        self.sign_out_due = false;
        self.unsettled = false;
    }

    /// Whether RMA knows who signed in. `None` when nobody did yet.
    fn identity_known(&self) -> Option<bool> {
        let known = self.provider_identity.is_some();
        (known || self.connected || self.nameless).then_some(known)
    }

    /// Nothing runs on the account from here on.
    fn disconnect(&mut self, custody: Custody) {
        self.nameless = self.identity_known() == Some(false);
        self.connected = false;
        self.sign_out_due = custody == Custody::InPlace;
        self.unsettled = false;
    }
}

type Registry = BTreeMap<Uuid, AccountRecord>;

fn root(data_dir: &Path, app_id: &str) -> PathBuf {
    data_dir.join("app-accounts").join(app_id)
}

fn load(root: &Path) -> Result<Registry, String> {
    match fs::read(root.join("registry.json")) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map_err(|_| "Couldn't read the saved App accounts.".to_string()),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(Registry::new()),
        Err(_) => Err("Couldn't read the saved App accounts.".to_string()),
    }
}

/// Whether this machine has ever saved an account of the App. Only looks for
/// the file; what is in it stays with [`AppAccounts`].
pub(crate) fn any(data_dir: &Path, app_id: &str) -> bool {
    root(data_dir, app_id).join("registry.json").is_file()
}

/// The accounts of every App on this machine.
pub(crate) struct Stores {
    data_dir: PathBuf,
    open: Mutex<BTreeMap<String, Arc<AppAccounts>>>,
}

impl Stores {
    /// Opens what is saved already, so a sign-in that was cut short is
    /// cleaned up at the start. The rest opens on first use.
    pub fn open(data_dir: &Path) -> Self {
        let stores = Self {
            data_dir: data_dir.to_path_buf(),
            open: Mutex::default(),
        };
        stores.saved();
        stores
    }

    /// The App's accounts, if it ever had one here.
    pub fn kept(&self, app: Arc<dyn AccountApp>) -> Option<Arc<AppAccounts>> {
        any(&self.data_dir, app.id()).then(|| self.of(app))
    }

    /// The Apps that have saved accounts here.
    pub fn saved(&self) -> Vec<Arc<AppAccounts>> {
        apps::all()
            .filter(|app| any(&self.data_dir, app.id()))
            .map(|app| self.of(app))
            .collect()
    }

    pub fn of(&self, app: Arc<dyn AccountApp>) -> Arc<AppAccounts> {
        let mut open = self.open.lock().unwrap_or_else(|err| err.into_inner());
        if app.may_change() {
            if let Some(before) = open.get(app.id()) {
                return Arc::new(AppAccounts {
                    app,
                    root: before.root.clone(),
                    lock: before.lock.clone(),
                });
            }
        }
        open.entry(app.id().to_owned())
            .or_insert_with(|| Arc::new(AppAccounts::open(&self.data_dir, app)))
            .clone()
    }

    /// Whether this machine ever had the account, deleted ones included. An
    /// error means its accounts could not be read, so nobody can say.
    pub fn has(&self, app_id: &str, id: &str) -> Result<bool, String> {
        if let Some(app) = apps::adapter(app_id) {
            return self.of(app).has(id);
        }
        // A plugin's App, which may not be here any more.
        let Some(id) = account_id(id)
            .ok()
            .filter(|_| crate::plugins::valid_name(app_id))
        else {
            return Ok(false);
        };
        Ok(load(&root(&self.data_dir, app_id))?.contains_key(&id))
    }

    /// The folder of an account this machine knows, signed in or not. A
    /// deleted one keeps its chats there.
    pub fn home(&self, app_id: &str, id: &str) -> Option<PathBuf> {
        let known = self.has(app_id, id).is_ok_and(|known| known);
        known.then(|| root(&self.data_dir, app_id).join("homes").join(id))
    }
}

/// Where the chats of added accounts are kept, by App: its ID, and each
/// account's home, ID and label.
pub(crate) fn histories(data_dir: &Path) -> Vec<(String, PathBuf, String, String)> {
    apps::all()
        .flat_map(|app| {
            let accounts = AppAccounts::at(data_dir, app);
            let app_id = accounts.app.id().to_owned();
            accounts
                .history_homes()
                .into_iter()
                .map(move |(home, id, label)| (app_id.clone(), home, id, label))
        })
        .collect()
}

/// The registration and refresh token to revoke at the provider.
pub(crate) type PlanGrant = (crate::siwc::Registration, String);

/// Whether a login may take the place of the one saved before. A login that
/// names nobody cannot stand in for one that did.
fn same_person(before: Option<&str>, now: &Identity) -> bool {
    match (before, now) {
        (None, _) => true,
        (Some(before), Identity::Known(now)) => before == now,
        (Some(_), Identity::Unavailable) => false,
        // Settled when the App is asked.
        (Some(_), Identity::AskApp) => true,
    }
}

/// Accounts as the person arranged them, then new ones by name.
fn arranged(registry: &Registry) -> Vec<Uuid> {
    let mut rows = registry
        .iter()
        .filter(|(_, row)| !row.deleted)
        .collect::<Vec<_>>();
    rows.sort_by_key(|(_, row)| (row.position.unwrap_or(usize::MAX), row.label.to_lowercase()));
    rows.into_iter().map(|(id, _)| *id).collect()
}

pub struct AppAccounts {
    app: Arc<dyn AccountApp>,
    root: PathBuf,
    lock: Arc<Mutex<()>>,
}

impl AppAccounts {
    pub fn open(data_dir: &Path, app: Arc<dyn AccountApp>) -> Self {
        let accounts = Self::at(data_dir, app);
        accounts.cleanup_stale_sign_ins(SystemTime::now());
        accounts.cleanup_leftovers();
        accounts
    }

    fn at(data_dir: &Path, app: Arc<dyn AccountApp>) -> Self {
        Self {
            root: root(data_dir, app.id()),
            app,
            lock: Arc::default(),
        }
    }

    pub(crate) fn app(&self) -> &dyn AccountApp {
        self.app.as_ref()
    }

    fn live<'a>(&self, registry: &'a Registry, id: Uuid) -> Result<&'a AccountRecord, String> {
        let row = registry.get(&id).ok_or("App account does not exist.")?;
        if row.deleted {
            return Err(self.deleted_account(&row.label));
        }
        Ok(row)
    }

    fn live_mut<'a>(
        &self,
        registry: &'a mut Registry,
        id: Uuid,
    ) -> Result<&'a mut AccountRecord, String> {
        let row = registry.get_mut(&id).ok_or("App account does not exist.")?;
        if row.deleted {
            return Err(self.deleted_account(&row.label));
        }
        Ok(row)
    }

    fn deleted_account(&self, label: &str) -> String {
        format!("The {} account ‘{label}’ was deleted.", self.app.name())
    }

    fn has(&self, id: &str) -> Result<bool, String> {
        let Ok(id) = account_id(id) else {
            return Ok(false);
        };
        Ok(self.load()?.contains_key(&id))
    }

    fn reconnect(&self, label: &str) -> String {
        format!(
            "Reconnect the {} account ‘{label}’ to continue.",
            self.app.name()
        )
    }

    pub fn list(&self) -> Result<Vec<AppAccountView>, String> {
        let _lock = self.lock()?;
        Ok(self.views(&self.load()?))
    }

    fn make_home(&self, id: Uuid) -> Result<PathBuf, String> {
        let home = self.home(id);
        for directory in [&self.homes(), &home] {
            create_private_dir(directory)
                .map_err(|_| format!("Couldn't save the {} sign-in.", self.app.name()))?;
        }
        Ok(home)
    }

    fn views(&self, registry: &Registry) -> Vec<AppAccountView> {
        arranged(registry)
            .into_iter()
            .map(|id| self.view(id, &registry[&id]))
            .collect()
    }

    /// Puts the named accounts in this order. An account the caller did not
    /// name keeps its place, so a console that cannot see every account, or
    /// that missed a new one, never moves what it does not know about.
    pub fn reorder(&self, ids: &[String]) -> Result<Vec<AppAccountView>, String> {
        let _lock = self.lock()?;
        let mut registry = self.load()?;
        let mut order = arranged(&registry);
        let mut named = Vec::new();
        for id in ids {
            let id = account_id(id)?;
            if order.contains(&id) && !named.contains(&id) {
                named.push(id);
            }
        }
        let mut next = named.clone().into_iter();
        for slot in &mut order {
            if named.contains(slot) {
                *slot = next.next().expect("one slot for each named account");
            }
        }
        for (position, id) in order.iter().enumerate() {
            self.live_mut(&mut registry, *id)?.position = Some(position);
        }
        self.save(&registry)?;
        Ok(self.views(&registry))
    }

    /// Takes the account off the list at once. `erase_sign_in` follows when
    /// the chats running on it have stopped.
    pub fn delete(&self, id: &str) -> Result<AppAccountView, String> {
        let _lock = self.lock()?;
        let id = account_id(id)?;
        let mut registry = self.load()?;
        let row = self.live_mut(&mut registry, id)?;
        row.deleted = true;
        row.disconnect(self.app.custody());
        row.position = None;
        let view = AppAccountView {
            id: id.to_string(),
            label: row.label.clone(),
            status: "deleted",
            auth_kind: self.plan_exists(id).then_some("chatgpt_plan"),
            warning: None,
            identity_known: row.identity_known(),
        };
        self.save(&registry)?;
        Ok(view)
    }

    /// Erases a deleted account's credentials and the setup that came along,
    /// never its transcripts. Answers the ChatGPT plan grant still to be
    /// revoked, if it had one.
    pub(crate) async fn erase_sign_in(&self, id: &str) -> Result<Option<PlanGrant>, String> {
        let id = account_id(id)?;
        let grant = self.erase_plan(id).await?;
        let forgotten = setup::forget(&self.home(id), self.app.brought());
        self.erase_auth(id)?;
        forgotten?;
        Ok(grant)
    }

    fn erase_auth(&self, id: Uuid) -> Result<(), String> {
        let home = self.home(id);
        let mut erased = Ok(());
        // A path through a link is not the account's own file.
        let files = self.app.credential_files().iter();
        for file in files.filter_map(|name| setup::inside(&home, name)) {
            if fs::remove_file(file).is_err_and(|err| err.kind() != ErrorKind::NotFound) {
                erased = Err("The account's local credentials could not be cleared.".to_string());
            }
        }
        if self.app.custody() == Custody::Key {
            keys::erase(&self.root, id)?;
        }
        erased
    }

    // A delete that was cut short, or a provider process that wrote its
    // credentials back while stopping, must not leave a sign-in behind. One
    // in the account's own folder is signed out first (`sign_outs_due`).
    fn cleanup_leftovers(&self) {
        for (id, row) in self.load().unwrap_or_default() {
            if row.deleted {
                if !row.sign_out_due {
                    let _ = self.erase_auth(id);
                    let _ = setup::forget(&self.home(id), self.app.brought());
                }
                let _ = self.erase_plan_file(id);
            }
        }
    }

    /// Asks the App who is signed in at `place`. `None` when its files say.
    pub(crate) async fn ask(
        &self,
        place: &Path,
        program: Option<&Program>,
    ) -> Option<Result<Status, String>> {
        let Some(program) = program else {
            let unknown = self.app.identity(place) == Ok(Identity::AskApp);
            return unknown.then(|| Err("The App is not available on this machine.".into()));
        };
        let answer = self.app.status(place, program)?.await;
        if answer != Ok(Status::SignedOut) {
            return Some(answer);
        }
        tokio::time::sleep(ASK_AGAIN).await;
        Some(self.app.status(place, program)?.await)
    }

    /// Checks with the App, right before a chat starts, that the account is
    /// still signed in as the same person. If it is not, it is disconnected.
    pub(crate) async fn confirm(&self, id: &str, program: Option<&Program>) -> Result<(), String> {
        let unsettled = self.is_unsettled(id);
        let home = match self.resolve(id) {
            Ok(home) => home,
            Err(lost) => {
                self.settle(id, false)?;
                return Err(lost);
            }
        };
        let Some(answer) = self.ask(&home, program).await else {
            return self.settle(id, true);
        };
        let _lock = self.lock()?;
        let id = account_id(id)?;
        let mut registry = self.load()?;
        let row = self.live_mut(&mut registry, id)?;
        match answer {
            Err(_) | Ok(Status::SignedIn(Identity::AskApp)) => Err(format!(
                "Couldn't check whether the {} account ‘{}’ is signed in. Try again.",
                self.app.name(),
                row.label
            )),
            Ok(Status::SignedIn(now)) if same_person(row.provider_identity.as_deref(), &now) => {
                if unsettled && row.unsettled {
                    row.unsettled = false;
                    self.save(&registry)?;
                }
                Ok(())
            }
            Ok(_) => {
                row.disconnect(self.app.custody());
                let refused = self.reconnect(&row.label);
                self.save(&registry)?;
                Err(refused)
            }
        }
    }

    /// Ends the doubt of an unsettled account whose own files say who is
    /// signed in: `same` when it is who it was.
    fn settle(&self, id: &str, same: bool) -> Result<(), String> {
        let _lock = self.lock()?;
        let mut registry = self.load()?;
        let row = registry.get_mut(&account_id(id)?);
        let Some(row) = row.filter(|row| row.unsettled) else {
            return Ok(());
        };
        if same {
            row.unsettled = false;
        } else {
            row.disconnect(self.app.custody());
        }
        self.save(&registry)
    }

    /// The accounts whose folder may still hold a login nobody uses.
    pub(crate) fn sign_outs_due(&self) -> Vec<String> {
        self.ids_of(|row| row.sign_out_due)
    }

    /// The accounts that a sign-in without an end may have left to someone
    /// else. `confirm` settles them.
    pub(crate) fn unsettled(&self) -> Vec<String> {
        self.ids_of(|row| row.unsettled)
    }

    pub(crate) fn is_unsettled(&self, id: &str) -> bool {
        self.unsettled().iter().any(|open| open == id)
    }

    fn ids_of(&self, wanted: impl Fn(&AccountRecord) -> bool) -> Vec<String> {
        let rows = self.load().unwrap_or_default().into_iter();
        rows.filter(|(_, row)| wanted(row))
            .map(|(id, _)| id.to_string())
            .collect()
    }

    /// Has the App sign a disconnected or deleted account out, then erases
    /// what is left of its login. An error means it could not be done whole.
    pub(crate) async fn sign_out(&self, id: &str, program: Option<&Program>) -> Result<(), String> {
        let id = account_id(id)?;
        let home = self.home(id);
        if self.load()?.get(&id).is_none_or(|row| row.connected) {
            return Ok(());
        }
        let in_place = self.app.custody() == Custody::InPlace;
        let signed_out = match program {
            _ if !home.is_dir() => Ok(()),
            None if in_place => Err("The App is not available on this machine.".into()),
            None => Ok(()),
            Some(program) => match self.app.sign_out(&home, program) {
                Some(asked) => tokio::time::timeout(SIGN_OUT_LIMIT, asked)
                    .await
                    .unwrap_or_else(|_| Err("The App took too long to sign out.".into())),
                None => Ok(()),
            },
        };
        let _lock = self.lock()?;
        let mut registry = self.load()?;
        let row = registry.get_mut(&id).ok_or("App account does not exist.")?;
        if row.connected {
            return Ok(());
        }
        let erased = self.erase_auth(id);
        if signed_out.is_ok() && erased.is_ok() && row.sign_out_due {
            row.sign_out_due = false;
            self.save(&registry)?;
        }
        signed_out.and(erased)
    }

    pub fn create(&self, label: &str) -> Result<AppAccountView, String> {
        let _lock = self.lock()?;
        let mut registry = self.load()?;
        let id = Uuid::new_v4();
        let row = AccountRecord {
            label: valid_label(label)?,
            provider_identity: None,
            connected: false,
            nameless: false,
            position: None,
            deleted: false,
            sign_out_due: false,
            unsettled: false,
        };
        let view = self.view(id, &row);
        registry.insert(id, row);
        self.save(&registry)?;
        Ok(view)
    }

    /// Refuses a name that another account of the App has, as nothing else
    /// tells the two apart. `id` is the account that gets the name. A peer is
    /// not told of ChatGPT plans, so not of their names either.
    pub fn name_free(&self, label: &str, id: Option<&str>, peer: bool) -> Result<(), String> {
        let _lock = self.lock()?;
        let registry = self.load()?;
        let name = |label: &str| label.trim().to_lowercase();
        let wanted = name(label);
        let own = id.and_then(|id| account_id(id).ok());
        if own.is_some_and(|id| {
            registry
                .get(&id)
                .is_some_and(|row| name(&row.label) == wanted)
        }) {
            return Ok(());
        }
        let taken = registry.iter().any(|(id, row)| {
            !row.deleted && name(&row.label) == wanted && !(peer && self.plan_exists(*id))
        });
        if taken {
            return Err(format!(
                "Another {} account has this name. Choose a different one.",
                self.app.name()
            ));
        }
        Ok(())
    }

    /// Renames an account, disconnects it, or both. `sign_out` follows a
    /// disconnect, when the chats running on it have stopped.
    pub fn update(
        &self,
        id: &str,
        label: Option<&str>,
        disconnect: bool,
    ) -> Result<AppAccountView, String> {
        let _lock = self.lock()?;
        let id = account_id(id)?;
        let mut registry = self.load()?;
        let row = self.live_mut(&mut registry, id)?;
        if disconnect && self.plan_exists(id) {
            return Err(format!(
                "Disconnect this account on the machine hosting {}.",
                self.app.name()
            ));
        }
        if let Some(label) = label {
            row.label = valid_label(label)?;
        }
        if disconnect {
            row.disconnect(self.app.custody());
        }
        let view = self.view(id, row);
        self.save(&registry)?;
        if disconnect && self.app.custody() != Custody::InPlace {
            // Gone at once. `sign_out` tries again, and says so if it can't.
            let _ = self.erase_auth(id);
        }
        Ok(view)
    }

    pub fn resolve(&self, id: &str) -> Result<PathBuf, String> {
        let _lock = self.lock()?;
        let id = account_id(id)?;
        let registry = self.load()?;
        let row = self.live(&registry, id).map_err(|gone| {
            format!("{gone} Its chats stay readable. Start a new chat to continue.")
        })?;
        if !self.is_ready(id, row) {
            return Err(self.reconnect(&row.label));
        }
        Ok(self.home(id))
    }

    /// How a chat starts on this account, and on nothing else.
    pub fn launch(&self, id: &str) -> Result<AccountLaunch, String> {
        let home = self.resolve(id)?;
        let _lock = self.lock()?;
        let key = if self.app.custody() == Custody::Key {
            Some(keys::read(&self.root, account_id(id)?)?)
        } else {
            None
        };
        // A ChatGPT plan runs in a bare home, which its driver insists on.
        if !self.is_plan(id) {
            self.app.prepare(&home)?;
        }
        self.app.launch(&home, key)
    }

    /// Saves the key an account runs on, in place of the one before. `owner`
    /// is whose it is. Also answers whether chats may still run on another
    /// key, which was the account's until now.
    pub fn save_key(
        &self,
        id: &str,
        key: &AccountKey,
        owner: Identity,
    ) -> Result<(AppAccountView, bool), String> {
        let _lock = self.lock()?;
        let id = account_id(id)?;
        let mut registry = self.load()?;
        let row = self.live_mut(&mut registry, id)?;
        if self.app.custody() != Custody::Key {
            return Err(format!("{} signs in without a key.", self.app.name()));
        }
        if !same_person(row.provider_identity.as_deref(), &owner) {
            return Err(format!(
                "This key is of a different {} account. Use Add account for it.",
                self.app.name()
            ));
        }
        let kept = keys::read(&self.root, id).is_ok_and(|before| {
            before.key.expose_secret() == key.key.expose_secret() && before.extra == key.extra
        });
        let replaced = row.connected && !kept;
        self.make_home(id)?;
        keys::save(&self.root, id, key)?;
        row.connect(owner);
        let view = self.view(id, row);
        self.save(&registry)?;
        Ok((view, replaced))
    }

    /// The folder the App signs in to: a temporary one, or the account's own.
    pub fn begin_sign_in(&self, id: &str, run_id: &str) -> Result<PathBuf, String> {
        let _lock = self.lock()?;
        let id = account_id(id)?;
        let run = Uuid::parse_str(run_id).map_err(|_| "Invalid sign-in ID.")?;
        let mut registry = self.load()?;
        let row = self.live_mut(&mut registry, id)?;
        if self.plan_exists(id) {
            return Err("Reconnect this account with Continue with ChatGPT.".into());
        }
        match self.app.custody() {
            Custody::Staged => {}
            Custody::InPlace => {
                let home = self.make_home(id)?;
                self.app.prepare(&home)?;
                // Until it finishes, whatever it leaves is nobody's, or may
                // be someone else's.
                if row.connected {
                    row.unsettled = true;
                } else {
                    row.sign_out_due = true;
                }
                self.save(&registry)?;
                return Ok(home);
            }
            Custody::Key => return Err("Add a key to this account instead.".into()),
        }
        let failed = || format!("Couldn't prepare {} sign-in.", self.app.name());
        let parent = self.staging().join(id.to_string());
        let stage = parent.join(run.to_string());
        // Make the parents private before the provider can write its credentials.
        for directory in [&self.staging(), &parent] {
            create_private_dir(directory).map_err(|_| failed())?;
        }
        fs::create_dir(&stage).map_err(|_| failed())?;
        create_private_dir(&stage).map_err(|_| failed())?;
        Ok(stage)
    }

    pub fn complete_sign_in(&self, id: &str, stage: &Path) -> Result<(), String> {
        let _lock = self.lock()?;
        let id = account_id(id)?;
        if self.stage_account(stage) != Some(id) {
            return Err("This sign-in belongs to a different App account.".to_string());
        }
        let mut registry = self.load()?;
        let row = self.live_mut(&mut registry, id)?;
        let name = self.app.name();
        let failed = || format!("Couldn't save the {name} sign-in.");
        let files = self.app.credential_files();
        let login = files
            .iter()
            .map(|file| (*file, read_login_file(stage, file)))
            .collect::<Vec<_>>();
        if login.iter().all(|(_, bytes)| bytes.is_none()) {
            return Err(format!("{name} didn't save sign-in credentials."));
        }
        // Validate the same snapshot that will replace the live credentials.
        let checked = stage.join(format!("checked-{}", Uuid::new_v4()));
        create_private_dir(&checked).map_err(|_| failed())?;
        write_login(&checked, &login).ok_or_else(failed)?;
        let identity = self.app.identity(&checked)?;
        if identity == Identity::AskApp {
            return Err(failed());
        }
        if !same_person(row.provider_identity.as_deref(), &identity) {
            return Err(format!(
                "Sign in with the original {name} account to reconnect. Use Add account for a different sign-in."
            ));
        }
        let home = self.make_home(id)?;
        write_login(&home, &login).ok_or_else(failed)?;
        row.connect(identity);
        self.save(&registry)
    }

    /// Ends a sign-in that `begin_sign_in` started, whichever way it went.
    /// Nothing half done is left behind, except in the account's own folder,
    /// where `sign_out` follows if one is due. `answer` is what `ask` got.
    pub fn finish_sign_in(
        &self,
        id: &str,
        place: &Path,
        outcome: Result<(), String>,
        answer: Option<Result<Status, String>>,
    ) -> Result<(), String> {
        if self.app.custody() == Custody::InPlace {
            let found = answer.unwrap_or_else(|| match self.app.identity(place) {
                Ok(identity) => Ok(Status::SignedIn(identity)),
                Err(_) => Ok(Status::SignedOut),
            });
            return self.finish_in_place(id, outcome, found);
        }
        let result = outcome.and_then(|()| self.complete_sign_in(id, place));
        self.discard_sign_in(place);
        result
    }

    /// The App wrote to the account's own folder, so its login may have
    /// changed even when the sign-in failed or was cancelled.
    fn finish_in_place(
        &self,
        id: &str,
        outcome: Result<(), String>,
        found: Result<Status, String>,
    ) -> Result<(), String> {
        let _lock = self.lock()?;
        let id = account_id(id)?;
        let mut registry = self.load()?;
        let row = self.live_mut(&mut registry, id)?;
        let name = self.app.name();
        let before = row.provider_identity.as_deref();
        let refused = match (outcome, found) {
            (_, Ok(Status::SignedIn(now))) if !same_person(before, &now) => {
                let why = if now == Identity::Unavailable {
                    format!("{name} didn't say which account signed in")
                } else {
                    format!("{name} signed in to a different account")
                };
                format!(
                    "{why}, so this account is disconnected. Sign in with the original account to reconnect. Use Add account for a different sign-in."
                )
            }
            (Err(error), Ok(Status::SignedOut)) => error,
            // The login that was there, or one `confirm` looks at first.
            (Err(error), found) => {
                if matches!(found, Ok(Status::SignedIn(now)) if now != Identity::AskApp) {
                    row.unsettled = false;
                    self.save(&registry)?;
                }
                return Err(error);
            }
            (Ok(()), Ok(Status::SignedOut)) => format!("{name} isn't signed in. Try again."),
            (Ok(()), Err(_) | Ok(Status::SignedIn(Identity::AskApp))) => {
                format!("Couldn't check who signed in to {name}. Try again.")
            }
            (Ok(()), Ok(Status::SignedIn(now))) => {
                row.connect(now);
                return self.save(&registry);
            }
        };
        row.disconnect(Custody::InPlace);
        self.save(&registry)?;
        Err(refused)
    }

    pub fn discard_sign_in(&self, stage: &Path) {
        // Only delete the staging tree we created, even if part of it
        // was replaced with a link while the provider was running.
        if self.stage_account(stage).is_none() {
            return;
        }
        let Ok(relative) = stage.strip_prefix(&self.root) else {
            return;
        };
        let (Some(root), Ok(stage)) = (self.resolved_root(), stage.canonicalize()) else {
            return;
        };
        if stage == root.join(relative) {
            let _ = fs::remove_dir_all(stage);
        }
    }

    fn cleanup_stale_sign_ins(&self, now: SystemTime) {
        let staging = self.staging();
        let (Some(root), Ok(resolved_staging)) = (self.resolved_root(), staging.canonicalize())
        else {
            return;
        };
        if resolved_staging != root.join("sign-ins") {
            return;
        }
        let Ok(accounts) = fs::read_dir(&staging) else {
            return;
        };
        for account in accounts.flatten() {
            let name = account.file_name();
            if !name.to_str().is_some_and(|name| account_id(name).is_ok())
                || !account.file_type().is_ok_and(|kind| kind.is_dir())
                || !account
                    .path()
                    .canonicalize()
                    .is_ok_and(|path| path == resolved_staging.join(name))
            {
                continue;
            }
            let Ok(stages) = fs::read_dir(account.path()) else {
                continue;
            };
            for stage in stages.flatten() {
                // A fresh stage could belong to another daemon still using
                // this directory. Leave more than the device login timeout.
                let old_directory = stage.metadata().is_ok_and(|metadata| {
                    metadata.is_dir()
                        && metadata.modified().is_ok_and(|modified| {
                            now.duration_since(modified)
                                .is_ok_and(|age| age >= STALE_SIGN_IN_AGE)
                        })
                });
                if old_directory {
                    self.discard_sign_in(&stage.path());
                }
            }
        }
    }

    fn lock(&self) -> Result<MutexGuard<'_, ()>, String> {
        self.lock
            .lock()
            .map_err(|_| "App accounts are temporarily unavailable.".to_string())
    }

    fn load(&self) -> Result<Registry, String> {
        load(&self.root)
    }

    fn save(&self, registry: &Registry) -> Result<(), String> {
        let err = "Couldn't save the App accounts.";
        create_private_dir(&self.root).map_err(|_| err)?;
        let bytes = serde_json::to_vec(registry).map_err(|_| err)?;
        write_private(&self.root.join("registry.json"), &bytes).map_err(|_| err.to_string())
    }

    fn view(&self, id: Uuid, row: &AccountRecord) -> AppAccountView {
        let plan = self.plan_exists(id);
        AppAccountView {
            id: id.to_string(),
            label: row.label.clone(),
            status: if self.is_ready(id, row) {
                "ready"
            } else {
                "disconnected"
            },
            auth_kind: plan.then_some("chatgpt_plan"),
            warning: None,
            identity_known: row.identity_known().filter(|_| !plan),
        }
    }

    fn is_ready(&self, id: Uuid, row: &AccountRecord) -> bool {
        if self.plan_exists(id) {
            return self.read_plan(id).is_ok_and(|profile| profile.connected());
        }
        if !row.connected {
            return false;
        }
        if self.app.custody() == Custody::Key {
            return keys::read(&self.root, id).is_ok();
        }
        self.app
            .identity(&self.home(id))
            .is_ok_and(|now| same_person(row.provider_identity.as_deref(), &now))
    }

    // Enumerate steady homes without checking or opening provider credentials.
    // Deleted accounts stay in: deleting one never takes its chats away.
    pub(crate) fn history_homes(&self) -> Vec<(PathBuf, String, String)> {
        self.load()
            .unwrap_or_default()
            .into_iter()
            .map(|(id, row)| (self.home(id), id.to_string(), row.label))
            .collect()
    }

    fn homes(&self) -> PathBuf {
        self.root.join("homes")
    }

    fn home(&self, id: Uuid) -> PathBuf {
        self.homes().join(id.to_string())
    }

    fn staging(&self) -> PathBuf {
        self.root.join("sign-ins")
    }

    fn resolved_root(&self) -> Option<PathBuf> {
        let data = self.root.parent()?.parent()?.canonicalize().ok()?;
        let root = self.root.canonicalize().ok()?;
        // The configured data directory may itself be a link. The paths
        // we append must remain under its resolved location.
        (root == data.join("app-accounts").join(self.app.id())).then_some(root)
    }

    fn stage_account(&self, stage: &Path) -> Option<Uuid> {
        let parent = stage.parent()?;
        let account = Uuid::parse_str(parent.file_name()?.to_str()?).ok()?;
        let run = Uuid::parse_str(stage.file_name()?.to_str()?).ok()?;
        (stage
            == self
                .staging()
                .join(account.to_string())
                .join(run.to_string()))
        .then_some(account)
    }
}

fn account_id(id: &str) -> Result<Uuid, String> {
    // Run lookup and persistence must use the same spelling for an ID.
    Uuid::parse_str(id)
        .ok()
        .filter(|parsed| parsed.to_string() == id)
        .ok_or_else(|| "App account does not exist.".to_string())
}

fn valid_label(label: &str) -> Result<String, String> {
    let label = label.trim();
    if label.is_empty() || label.chars().any(char::is_control) {
        return Err("Enter a name for the account.".to_string());
    }
    Ok(label.to_string())
}

/// A login file under `home`: a plain file of a sane size, and never one
/// reached through a link.
fn read_login_file(home: &Path, name: &str) -> Option<Vec<u8>> {
    let path = setup::inside(home, name)?;
    let metadata = fs::symlink_metadata(&path).ok()?;
    if !metadata.is_file() || metadata.len() > MAX_AUTH_BYTES {
        return None;
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .ok()?
        .take(MAX_AUTH_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() as u64 <= MAX_AUTH_BYTES).then_some(bytes)
}

/// Writes a whole login. A file this one does not have goes, so two logins
/// never mix.
fn write_login(home: &Path, login: &[(&str, Option<Vec<u8>>)]) -> Option<()> {
    for (name, bytes) in login {
        let path = setup::inside(home, name)?;
        match bytes {
            Some(bytes) => {
                create_private_dir(path.parent()?).ok()?;
                write_private(&path, bytes).ok()?;
            }
            None => match fs::remove_file(path) {
                Err(err) if err.kind() != ErrorKind::NotFound => return None,
                _ => {}
            },
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::apps::{self, fixture};
    use super::{AccountKey, AppAccounts, Identity, Program, Stores};
    use base64::Engine;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use serde_json::json;
    use std::path::{Path, PathBuf};

    fn open(data_dir: &Path) -> AppAccounts {
        open_app(data_dir, "codex")
    }

    fn open_app(data_dir: &Path, app_id: &str) -> AppAccounts {
        AppAccounts::open(data_dir, apps::adapter(app_id).unwrap())
    }

    fn auth(home: &Path, user: &str, workspace: &str, token: &str) {
        let claims = json!({
            "https://api.openai.com/auth": {
                "chatgpt_user_id": user, "chatgpt_account_id": workspace
            }
        });
        let id_token = format!("e30.{}.fixture", URL_SAFE_NO_PAD.encode(claims.to_string()));
        let bytes = serde_json::to_vec(&json!({
            "auth_mode": "chatgpt",
            "tokens": {
                "id_token": id_token, "access_token": token,
                "refresh_token": "fixture-refresh", "account_id": workspace
            }
        }))
        .unwrap();
        std::fs::write(home.join("auth.json"), bytes).unwrap();
    }

    fn stage(accounts: &AppAccounts, id: &str, user: &str, workspace: &str) -> PathBuf {
        let stage = accounts
            .begin_sign_in(id, &uuid::Uuid::new_v4().to_string())
            .unwrap();
        auth(&stage, user, workspace, "fixture-access");
        stage
    }

    #[test]
    fn accounts_support_custom_names_and_more_than_two_sign_ins() {
        let data = tempfile::tempdir().unwrap();
        let accounts = open(data.path());
        let label = "研究 / Team #3 ✨".repeat(20);
        let named = accounts.create(&label).unwrap();
        for number in 1..=20 {
            accounts.create(&format!("Client {number}")).unwrap();
        }
        let renamed = format!("{label} (archive)");
        accounts.update(&named.id, Some(&renamed), false).unwrap();
        let saved = open(data.path()).list().unwrap();
        assert_eq!(saved.len(), 21);
        assert!(
            saved
                .iter()
                .any(|row| row.id == named.id && row.label == renamed)
        );
    }

    fn labels(accounts: &AppAccounts) -> Vec<String> {
        let rows = accounts.list().unwrap();
        rows.into_iter().map(|row| row.label).collect()
    }

    #[test]
    fn accounts_keep_the_order_a_person_gives_them_and_new_ones_go_last() {
        let data = tempfile::tempdir().unwrap();
        let accounts = open(data.path());
        let [a, b, c] = ["Alpha", "Beta", "Gamma"].map(|name| accounts.create(name).unwrap().id);
        assert_eq!(labels(&accounts), ["Alpha", "Beta", "Gamma"]);
        accounts
            .reorder(&[c.clone(), a.clone(), b.clone()])
            .unwrap();
        accounts.create("Aardvark").unwrap();
        let accounts = open(data.path());
        assert_eq!(labels(&accounts), ["Gamma", "Alpha", "Beta", "Aardvark"]);

        // A caller that knows only some accounts moves only those, and a
        // repeated or unknown ID changes nothing.
        let unknown = uuid::Uuid::new_v4().to_string();
        accounts
            .reorder(&[b.clone(), unknown, c.clone(), b.clone()])
            .unwrap();
        assert_eq!(labels(&accounts), ["Beta", "Alpha", "Gamma", "Aardvark"]);
        assert!(accounts.reorder(&["../elsewhere".into()]).is_err());

        accounts.delete(&a).unwrap();
        accounts.reorder(&[a, c, b]).unwrap();
        assert_eq!(labels(&accounts), ["Gamma", "Beta", "Aardvark"]);
    }

    #[tokio::test]
    async fn deleting_an_account_erases_its_sign_in_and_keeps_its_chats() {
        let data = tempfile::tempdir().unwrap();
        let accounts = open(data.path());
        let account = accounts.create("Work").unwrap();
        let signed_in = stage(&accounts, &account.id, "user-1", "workspace-1");
        accounts.complete_sign_in(&account.id, &signed_in).unwrap();
        let home = accounts.resolve(&account.id).unwrap();
        let chat = home.join("fixture-session.jsonl");
        std::fs::write(&chat, "previous chat").unwrap();
        let late = stage(&accounts, &account.id, "user-1", "workspace-1");

        assert_eq!(accounts.delete(&account.id).unwrap().status, "deleted");
        assert!(accounts.erase_sign_in(&account.id).await.unwrap().is_none());
        assert!(!home.join("auth.json").exists());
        assert_eq!(std::fs::read_to_string(&chat).unwrap(), "previous chat");
        assert!(accounts.list().unwrap().is_empty());
        assert!(accounts.resolve(&account.id).unwrap_err().contains("Work"));
        assert!(accounts.complete_sign_in(&account.id, &late).is_err());
        assert!(accounts.update(&account.id, Some("Back"), false).is_err());
        assert!(accounts.delete(&account.id).is_err());

        // A provider process that was still stopping can write its sign-in
        // back. The next start clears it and still lists the chats' home.
        std::fs::copy(late.join("auth.json"), home.join("auth.json")).unwrap();
        let accounts = open(data.path());
        assert!(!home.join("auth.json").exists());
        assert_eq!(accounts.history_homes()[0].0, home);
        assert!(chat.exists());
    }

    #[test]
    fn account_homes_and_labels_survive_restart_without_sharing_credentials() {
        let data = tempfile::tempdir().unwrap();
        let accounts = open(data.path());
        let work = accounts.create(" Work ").unwrap();
        let personal = accounts.create("Personal").unwrap();
        assert_eq!(work.label, "Work");
        assert_eq!(work.status, "disconnected");
        assert!(accounts.resolve(&work.id).is_err());
        for (account, identity) in [(&work, "work-user"), (&personal, "personal-user")] {
            let stage = stage(&accounts, &account.id, identity, "workspace-1");
            accounts.complete_sign_in(&account.id, &stage).unwrap();
            accounts.discard_sign_in(&stage);
            assert!(!stage.exists());
        }

        let accounts = open(data.path());
        let work_home = accounts.resolve(&work.id).unwrap();
        let personal_home = accounts.resolve(&personal.id).unwrap();
        assert_ne!(work_home, personal_home);
        assert_ne!(
            std::fs::read(work_home.join("auth.json")).unwrap(),
            std::fs::read(personal_home.join("auth.json")).unwrap()
        );
        let visible = serde_json::to_value(accounts.list().unwrap()).unwrap();
        assert_eq!(
            visible,
            json!([
                { "id": personal.id, "label": "Personal", "status": "ready", "identity_known": true },
                { "id": work.id, "label": "Work", "status": "ready", "identity_known": true }
            ])
        );
        let other_machine = tempfile::tempdir().unwrap();
        assert!(open(other_machine.path()).resolve(&work.id).is_err());
    }

    #[test]
    fn reconnect_rejects_another_provider_user_or_workspace_and_keeps_chat_home() {
        let data = tempfile::tempdir().unwrap();
        let accounts = open(data.path());
        let account = accounts.create("Work").unwrap();
        let first = stage(&accounts, &account.id, "user-1", "workspace-1");
        accounts.complete_sign_in(&account.id, &first).unwrap();
        let home = accounts.resolve(&account.id).unwrap();
        let auth_path = home.join("auth.json");
        let original_auth = std::fs::read(&auth_path).unwrap();
        let chat = home.join("fixture-session.jsonl");
        std::fs::write(&chat, "previous chat").unwrap();
        for (user, workspace) in [("user-2", "workspace-1"), ("user-1", "workspace-2")] {
            let candidate = stage(&accounts, &account.id, user, workspace);
            assert!(accounts.complete_sign_in(&account.id, &candidate).is_err());
            assert_eq!(std::fs::read(&auth_path).unwrap(), original_auth);
        }
        let row = accounts
            .update(&account.id, Some("New name"), true)
            .unwrap();
        assert_eq!(row.status, "disconnected");
        assert_eq!(row.label, "New name");
        assert!(!auth_path.exists());
        // A provider child may still be shutting down and write credentials
        // after disconnect. That can't make the account available again.
        std::fs::write(&auth_path, original_auth).unwrap();
        assert!(accounts.resolve(&account.id).is_err());

        let existing = stage(&accounts, &account.id, "user-1", "workspace-1");
        auth(
            &existing,
            "user-1",
            "workspace-1",
            "fixture-refreshed-token",
        );
        accounts.complete_sign_in(&account.id, &existing).unwrap();
        assert_eq!(accounts.resolve(&account.id).unwrap(), home);
        assert_eq!(std::fs::read_to_string(chat).unwrap(), "previous chat");
    }

    #[test]
    fn rejects_foreign_stages_and_unrecognized_or_replaced_credentials() {
        let data = tempfile::tempdir().unwrap();
        let accounts = open(data.path());
        let first = accounts.create("First").unwrap();
        let second = accounts.create("Second").unwrap();
        let stage = stage(&accounts, &first.id, "user-1", "workspace-1");
        assert!(accounts.complete_sign_in(&second.id, &stage).is_err());
        assert!(accounts.begin_sign_in(&first.id, "../elsewhere").is_err());
        let outside = tempfile::tempdir().unwrap();
        accounts.discard_sign_in(outside.path());
        assert!(outside.path().exists());
        accounts.complete_sign_in(&first.id, &stage).unwrap();
        let home = accounts.resolve(&first.id).unwrap();
        let alias = format!("urn:uuid:{}", first.id);
        assert!(accounts.resolve(&alias).is_err());
        assert!(
            accounts
                .begin_sign_in(&alias, &uuid::Uuid::new_v4().to_string())
                .is_err()
        );
        auth(&home, "unexpected-user", "workspace-1", "fixture-access");
        assert!(accounts.resolve(&first.id).is_err());
        assert_eq!(accounts.list().unwrap()[0].status, "disconnected");
        assert!(accounts.resolve("../../home").is_err());
        assert!(accounts.create(" \n ").is_err());
    }

    #[test]
    fn startup_reclaims_stale_stages_without_touching_fresh_or_unrelated_paths() {
        use std::time::{Duration, SystemTime};

        let data = tempfile::tempdir().unwrap();
        let accounts = open(data.path());
        let row = accounts.create("Work").unwrap();
        let completed = stage(&accounts, &row.id, "user-1", "workspace-1");
        accounts.complete_sign_in(&row.id, &completed).unwrap();
        let durable = accounts.resolve(&row.id).unwrap();
        let unrelated = completed.with_file_name("keep-this");
        std::fs::create_dir(&unrelated).unwrap();

        let reopened = open(data.path());
        assert!(completed.exists());
        reopened.cleanup_stale_sign_ins(SystemTime::now() + Duration::from_secs(3601));
        assert!(!completed.exists());
        assert!(unrelated.exists());
        assert_eq!(reopened.resolve(&row.id).unwrap(), durable);
    }

    fn begin(accounts: &AppAccounts, id: &str) -> PathBuf {
        let run = uuid::Uuid::new_v4().to_string();
        accounts.begin_sign_in(id, &run).unwrap()
    }

    #[test]
    fn a_staged_login_is_saved_whole_and_never_mixed_with_the_one_before() {
        let data = tempfile::tempdir().unwrap();
        let accounts = open_app(data.path(), fixture::STAGED);
        let id = accounts.create("Work").unwrap().id;
        let place = begin(&accounts, &id);
        let missing = accounts
            .finish_sign_in(&id, &place, Ok(()), None)
            .unwrap_err();
        assert_eq!(missing, "Fixture didn't save sign-in credentials.");
        assert!(!place.exists());

        let place = begin(&accounts, &id);
        fixture::sign_in(&place, Some("one"));
        std::fs::create_dir(place.join("nested")).unwrap();
        std::fs::write(place.join(fixture::EXTRA_FILE), "first").unwrap();
        accounts.finish_sign_in(&id, &place, Ok(()), None).unwrap();
        let home = accounts.launch(&id).unwrap().home;
        assert!(home.starts_with(data.path().join("app-accounts").join(fixture::STAGED)));
        assert!(home.join("prepared").exists());
        assert!(home.join(fixture::EXTRA_FILE).exists());

        // Someone else, or a login that names nobody, changes nothing.
        for who in [Some("two"), None] {
            let place = begin(&accounts, &id);
            fixture::sign_in(&place, who);
            let refused = accounts
                .finish_sign_in(&id, &place, Ok(()), None)
                .unwrap_err();
            assert!(refused.contains("original Fixture account"), "{refused}");
            assert!(accounts.launch(&id).is_ok());
            assert!(home.join(fixture::EXTRA_FILE).exists());
        }
        let place = begin(&accounts, &id);
        fixture::sign_in(&place, Some("one"));
        accounts.finish_sign_in(&id, &place, Ok(()), None).unwrap();
        assert!(!home.join(fixture::EXTRA_FILE).exists());
    }

    fn program() -> Program {
        Program::Cli(openremote_harness::Resolution::Executable(
            env!("CARGO").into(),
        ))
    }

    #[tokio::test]
    async fn a_login_in_place_by_someone_else_disconnects_the_account() {
        let data = tempfile::tempdir().unwrap();
        let accounts = open_app(data.path(), fixture::IN_PLACE);
        let id = accounts.create("Work").unwrap().id;
        let home = begin(&accounts, &id);
        let login = home.join(fixture::LOGIN_FILE);
        let program = program();

        // Cancelled, or cut short by a restart: no half login stays.
        fixture::sign_in(&home, Some("one"));
        let cancelled = accounts.finish_sign_in(&id, &home, Err("Cancelled.".into()), None);
        assert_eq!(cancelled.unwrap_err(), "Cancelled.");
        assert!(accounts.launch(&id).is_err());
        let accounts = open_app(data.path(), fixture::IN_PLACE);
        assert!(accounts.launch(&id).is_err());
        assert_eq!(accounts.sign_outs_due(), std::slice::from_ref(&id));
        accounts.sign_out(&id, Some(&program)).await.unwrap();
        assert!(!login.exists() && accounts.sign_outs_due().is_empty());

        begin(&accounts, &id);
        fixture::sign_in(&home, Some("one"));
        accounts.finish_sign_in(&id, &home, Ok(()), None).unwrap();
        // Cancelling a reconnect that changed nothing keeps the account.
        begin(&accounts, &id);
        assert_eq!(accounts.unsettled(), std::slice::from_ref(&id));
        let cancelled = accounts.finish_sign_in(&id, &home, Err("Cancelled.".into()), None);
        assert!(cancelled.is_err());
        assert_eq!(accounts.launch(&id).unwrap().home, home);
        assert!(accounts.sign_outs_due().is_empty() && accounts.unsettled().is_empty());

        // Another person's login is there even if RMA stopped right then.
        begin(&accounts, &id);
        fixture::sign_in(&home, Some("two"));
        let accounts = open_app(data.path(), fixture::IN_PLACE);
        assert!(accounts.launch(&id).is_err());
        let refused = accounts
            .finish_sign_in(&id, &home, Ok(()), None)
            .unwrap_err();
        assert!(refused.contains("a different account"), "{refused}");
        assert!(refused.contains("is disconnected"), "{refused}");
        assert_eq!(accounts.list().unwrap()[0].status, "disconnected");
        accounts.sign_out(&id, Some(&program)).await.unwrap();
        assert!(!login.exists());

        begin(&accounts, &id);
        fixture::sign_in(&home, Some("one"));
        accounts.finish_sign_in(&id, &home, Ok(()), None).unwrap();
        assert_eq!(accounts.list().unwrap()[0].status, "ready");
        // A late sign-out never touches an account that is connected again.
        accounts.sign_out(&id, Some(&program)).await.unwrap();
        assert!(login.exists());
    }

    /// Signs in to `ASKED` as `who`, by its own answer.
    async fn sign_in_asked(accounts: &AppAccounts, id: &str, who: &str) -> Result<(), String> {
        let home = begin(accounts, id);
        fixture::sign_in(&home, Some(who));
        let answer = accounts.ask(&home, Some(&program())).await;
        accounts.finish_sign_in(id, &home, Ok(()), answer)
    }

    #[tokio::test]
    async fn an_app_that_must_be_asked_is_asked_twice_before_it_counts_as_signed_out() {
        let data = tempfile::tempdir().unwrap();
        let accounts = open_app(data.path(), fixture::ASKED);
        let id = accounts.create("Work").unwrap().id;
        let program = program();
        // Its files alone never connect it.
        let home = begin(&accounts, &id);
        let unasked = accounts
            .finish_sign_in(&id, &home, Ok(()), None)
            .unwrap_err();
        assert!(unasked.contains("Couldn't check who"), "{unasked}");
        sign_in_asked(&accounts, &id, "one").await.unwrap();
        accounts.confirm(&id, Some(&program)).await.unwrap();

        std::fs::write(home.join(fixture::BLINK_FILE), "").unwrap();
        accounts.confirm(&id, Some(&program)).await.unwrap();
        // No answer is not "signed out".
        let unsure = accounts.confirm(&id, None).await.unwrap_err();
        assert!(unsure.contains("Couldn't check"), "{unsure}");
        assert!(accounts.launch(&id).is_ok());

        std::fs::remove_file(home.join(fixture::LOGIN_FILE)).unwrap();
        let gone = accounts.confirm(&id, Some(&program)).await.unwrap_err();
        assert!(gone.contains("Reconnect the Fixture account"), "{gone}");
        assert!(accounts.launch(&id).is_err());

        let other = sign_in_asked(&accounts, &id, "two").await.unwrap_err();
        assert!(other.contains("a different account"), "{other}");
        sign_in_asked(&accounts, &id, "one").await.unwrap();
        // Someone else signed in behind RMA's back.
        fixture::sign_in(&home, Some("two"));
        assert!(accounts.confirm(&id, Some(&program)).await.is_err());
        assert!(accounts.launch(&id).is_err());
    }

    #[tokio::test]
    async fn a_reconnect_without_an_answer_is_open_until_the_app_is_asked() {
        for (app, asked) in [(fixture::IN_PLACE, false), (fixture::ASKED, true)] {
            let data = tempfile::tempdir().unwrap();
            let accounts = open_app(data.path(), app);
            let id = accounts.create("Work").unwrap().id;
            let program = program();
            let home = begin(&accounts, &id);
            fixture::sign_in(&home, Some("one"));
            let answer = accounts.ask(&home, Some(&program)).await;
            accounts.finish_sign_in(&id, &home, Ok(()), answer).unwrap();
            assert!(accounts.unsettled().is_empty());

            // Cut short: the next run of RMA still knows.
            begin(&accounts, &id);
            let accounts = open_app(data.path(), app);
            assert_eq!(accounts.unsettled(), std::slice::from_ref(&id));
            if asked {
                assert!(accounts.confirm(&id, None).await.is_err());
                let cancelled = Err("Cancelled.".into());
                let _ = accounts.finish_sign_in(&id, &home, cancelled, None);
                assert!(accounts.is_unsettled(&id), "nobody said who it is");
            }
            accounts.confirm(&id, Some(&program)).await.unwrap();
            assert!(accounts.unsettled().is_empty());

            begin(&accounts, &id);
            fixture::sign_in(&home, Some("two"));
            assert!(accounts.confirm(&id, Some(&program)).await.is_err());
            assert_eq!(accounts.list().unwrap()[0].status, "disconnected");
            assert!(accounts.unsettled().is_empty());
            assert_eq!(accounts.sign_outs_due(), std::slice::from_ref(&id));
        }
    }

    #[tokio::test]
    async fn the_app_signs_out_before_anything_is_erased() {
        let data = tempfile::tempdir().unwrap();
        let accounts = open_app(data.path(), fixture::ASKED);
        let id = accounts.create("Work").unwrap().id;
        for deleted in [false, true] {
            sign_in_asked(&accounts, &id, "one").await.unwrap();
            let home = accounts.resolve(&id).unwrap();
            let _ = std::fs::remove_file(home.join(fixture::SIGNED_OUT_FILE));
            if deleted {
                accounts.delete(&id).unwrap();
            } else {
                accounts.update(&id, None, true).unwrap();
            }
            // Without its program it can't, so it stays due for next time.
            assert!(accounts.sign_out(&id, None).await.is_err());
            fixture::sign_in(&home, Some("one"));
            let accounts = open_app(data.path(), fixture::ASKED);
            assert_eq!(accounts.sign_outs_due(), std::slice::from_ref(&id));
            accounts.sign_out(&id, Some(&program())).await.unwrap();
            assert!(home.join(fixture::SIGNED_OUT_FILE).exists());
            assert!(!home.join(fixture::LOGIN_FILE).exists());
            assert!(accounts.sign_outs_due().is_empty());
        }
    }

    #[tokio::test]
    async fn a_deleted_account_keeps_its_chats_and_not_the_setup() {
        let data = tempfile::tempdir().unwrap();
        let accounts = open_app(data.path(), fixture::STAGED);
        let id = accounts.create("Work").unwrap().id;
        let place = begin(&accounts, &id);
        fixture::sign_in(&place, Some("one"));
        accounts.finish_sign_in(&id, &place, Ok(()), None).unwrap();
        let home = accounts.launch(&id).unwrap().home;
        std::fs::write(home.join("chat.jsonl"), "a chat").unwrap();
        accounts.update(&id, None, true).unwrap();
        assert!(home.join("prepared").exists(), "it may be connected again");
        accounts.delete(&id).unwrap();
        accounts.erase_sign_in(&id).await.unwrap();
        assert!(!home.join("prepared").exists());

        // An App that was still stopping, or an RMA that left it there.
        std::fs::write(home.join("prepared"), "").unwrap();
        open_app(data.path(), fixture::STAGED);
        assert!(!home.join("prepared").exists());
        assert!(home.join("chat.jsonl").exists());
    }

    #[test]
    fn an_app_that_names_nobody_still_connects() {
        let data = tempfile::tempdir().unwrap();
        let accounts = open_app(data.path(), fixture::STAGED);
        let id = accounts.create("Work").unwrap().id;
        let place = begin(&accounts, &id);
        fixture::sign_in(&place, None);
        accounts.finish_sign_in(&id, &place, Ok(()), None).unwrap();
        assert!(accounts.launch(&id).is_ok());
    }

    #[test]
    fn each_account_says_whether_it_is_known_who_signed_in() {
        let data = tempfile::tempdir().unwrap();
        let accounts = open_app(data.path(), fixture::STAGED);
        let known = || accounts.list().unwrap()[0].identity_known;
        let id = accounts.create("Work").unwrap().id;
        assert_eq!(known(), None, "nobody signed in yet");
        accounts.update(&id, None, true).unwrap();
        assert_eq!(known(), None);
        let sign_in = |who| {
            let place = begin(&accounts, &id);
            fixture::sign_in(&place, who);
            accounts.finish_sign_in(&id, &place, Ok(()), None).unwrap();
        };
        sign_in(None);
        assert_eq!(known(), Some(false));
        accounts.update(&id, None, true).unwrap();
        assert_eq!(known(), Some(false), "a reconnect cannot be checked");
        sign_in(Some("a"));
        accounts.update(&id, None, true).unwrap();
        assert_eq!(known(), Some(true));
    }

    #[test]
    fn two_accounts_of_an_app_never_share_a_name() {
        let data = tempfile::tempdir().unwrap();
        let accounts = open_app(data.path(), fixture::STAGED);
        let [work, home] = ["Work", "Home"].map(|name| accounts.create(name).unwrap().id);
        for (name, id, peer) in [(" work ", None, false), ("WORK", Some(&home), true)] {
            let refused = accounts.name_free(name, id.map(String::as_str), peer);
            assert!(refused.unwrap_err().contains("Choose a different one"));
        }
        accounts.name_free("work", Some(&work), false).unwrap();
        accounts.name_free("Other", None, false).unwrap();
        accounts.delete(&work).unwrap();
        accounts.name_free("Work", Some(&home), false).unwrap();
        let other = open_app(data.path(), fixture::KEY);
        other.name_free("Home", None, false).unwrap();
    }

    #[tokio::test]
    async fn a_key_account_runs_on_its_own_key_or_not_at_all() {
        let data = tempfile::tempdir().unwrap();
        let accounts = open_app(data.path(), fixture::KEY);
        let id = accounts.create("Work").unwrap().id;
        let run = uuid::Uuid::new_v4().to_string();
        assert!(accounts.begin_sign_in(&id, &run).is_err());
        let refused = accounts.launch(&id).unwrap_err();
        assert!(refused.contains("Reconnect the Fixture account"));

        let key = AccountKey::typed("made-up-key", Some("team")).unwrap();
        let nobody = || Identity::Unavailable;
        let (saved, replaced) = accounts.save_key(&id, &key, nobody()).unwrap();
        assert_eq!((saved.status, replaced), ("ready", false));
        let launch = open_app(data.path(), fixture::KEY).launch(&id).unwrap();
        assert!(!format!("{launch:?}").contains("made-up-key"));
        let (name, secret) = launch.secret.unwrap();
        assert_eq!(name, "FIXTURE_KEY");
        assert_eq!(secret.expose_secret(), "made-up-key");
        assert_eq!(launch.env[1], ("FIXTURE_TEAM".into(), "team".into()));

        // Another key, or the same one for another team, is a replacement.
        for (text, team, replaces) in [
            ("made-up-key", Some("team"), false),
            ("made-up-key", None, true),
            ("another-key", None, true),
        ] {
            let typed = AccountKey::typed(text, team).unwrap();
            let (_, replaced) = accounts.save_key(&id, &typed, nobody()).unwrap();
            assert_eq!(replaced, replaces, "{text} {team:?}");
        }

        accounts.update(&id, None, true).unwrap();
        assert!(accounts.launch(&id).is_err());
        let (_, replaced) = accounts.save_key(&id, &key, nobody()).unwrap();
        assert!(!replaced, "nothing ran on a disconnected account");
        accounts.delete(&id).unwrap();
        accounts.erase_sign_in(&id).await.unwrap();
        assert!(accounts.save_key(&id, &key, nobody()).is_err());
        let keys = data
            .path()
            .join("app-accounts")
            .join(fixture::KEY)
            .join("keys");
        assert_eq!(std::fs::read_dir(keys).unwrap().count(), 0);

        let codex = open(data.path());
        let id = codex.create("Work").unwrap().id;
        assert!(codex.save_key(&id, &key, nobody()).is_err());
    }

    #[test]
    fn a_key_of_someone_else_does_not_take_the_place_of_one() {
        let data = tempfile::tempdir().unwrap();
        let accounts = open_app(data.path(), fixture::KEY);
        let id = accounts.create("Work").unwrap().id;
        let of = |who: &str| Identity::Known(who.into());
        let key = |text: &str| AccountKey::typed(text, None).unwrap();
        accounts.save_key(&id, &key("one"), of("a")).unwrap();
        for owner in [of("b"), Identity::Unavailable] {
            let refused = accounts.save_key(&id, &key("two"), owner).unwrap_err();
            assert!(refused.contains("a different Fixture account"), "{refused}");
        }
        let secret = accounts.launch(&id).unwrap().secret.unwrap().1;
        assert_eq!(secret.expose_secret(), "one");
        assert!(accounts.save_key(&id, &key("two"), of("a")).unwrap().1);
    }

    #[test]
    fn each_app_has_its_own_accounts() {
        let data = tempfile::tempdir().unwrap();
        let stores = Stores::open(data.path());
        let of = |id: &str| stores.of(apps::adapter(id).unwrap());
        let codex = of("codex").create("Work").unwrap().id;
        let other = of(fixture::STAGED).create("Work").unwrap().id;
        assert!(std::sync::Arc::ptr_eq(&of("codex"), &of("codex")));
        let has = |app: &str, id: &str| stores.has(app, id).unwrap();
        assert!(has("codex", &codex) && has(fixture::STAGED, &other));
        assert!(!has("codex", &other) && !has("claude", &codex));
        assert!(of(fixture::STAGED).launch(&codex).is_err());
        of("codex").delete(&codex).unwrap();
        assert!(has("codex", &codex), "a deleted account is still known");
        let homes = super::histories(data.path());
        let homes = homes.iter().map(|home| (&*home.0, &*home.2));
        assert_eq!(
            homes.collect::<Vec<_>>(),
            [("codex", &*codex), (fixture::STAGED, &*other)]
        );

        // Accounts that can't be read are not accounts that aren't there.
        let registry = data.path().join("app-accounts/codex/registry.json");
        std::fs::write(registry, "damaged").unwrap();
        assert!(stores.has("codex", &codex).is_err());
    }
}

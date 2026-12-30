//! What each App needs to run on several accounts. The store, the sign-in
//! runner and the console are the same for all of them.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;

pub(crate) use openremote_core::model::AccountKeyForm as KeyForm;
use openremote_core::model::{AccountSignIn, HarnessAccounts};
use openremote_harness::{AccountLaunch, ModelDescriptor, Resolution};

use super::keys::AccountKey;
use super::program::Program;
use crate::plugins::HarnessSpec;

mod agy;
mod claude;
mod codex;
mod copilot;
mod cursor;
#[cfg(test)]
pub(crate) mod fixture;
mod freehand;
mod grok;
mod hermes;
mod kilo;
mod muse;
mod opencode;
mod pi;
mod plugin;
mod provider_env;
mod web;

/// Where an account's login is made and kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Custody {
    /// The App signs in to a temporary folder, and the checked login is saved.
    Staged,
    /// The App signs in to the account's own folder, and nothing is moved.
    InPlace,
    /// RMA keeps a key and hands it to the App.
    Key,
}

/// Who an account's login belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Identity {
    Known(String),
    /// Signed in, and the App names nobody.
    Unavailable,
    /// The files don't tell. Only the App's own command does
    /// ([`AccountApp::status`]), so it must have one.
    AskApp,
}

/// What an App answers about the account it is run on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Status {
    SignedIn(Identity),
    SignedOut,
}

/// An App's own command at work. An error means it gave no answer.
pub(crate) type Asked<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

#[derive(Clone, Debug)]
pub(crate) enum Login {
    /// Codex's own methods (`CodexSignInMethod`).
    Codex,
    /// The App's login command, relayed.
    Command {
        args: Vec<String>,
        /// The App opens its page itself, so none is caught.
        opens_own_page: bool,
        /// Its prompt takes a pasted code.
        pastes_code: bool,
    },
    /// RMA's own ChatGPT exchange for Pi.
    PiChatGpt,
    /// Muse's own login, asked for over its protocol. A pasted API key signs
    /// in with that instead.
    Muse,
    Key(KeyForm),
}

pub(crate) trait AccountApp: Send + Sync {
    /// Also the folder name of the App's accounts.
    fn id(&self) -> &str;
    fn name(&self) -> &str;
    fn custody(&self) -> Custody;
    fn login(&self) -> Login;
    /// What the person should know before signing in to an added account.
    fn caution(&self) -> Option<&str> {
        None
    }
    /// Why this installed version cannot have accounts, if it cannot. `None`
    /// is a version nobody has asked for yet.
    fn unsupported(&self, version: Option<&str>) -> Option<String>;
    /// Links or copies the person's setup in. Never credentials. Safe to
    /// repeat before each launch.
    fn prepare(&self, home: &Path) -> Result<(), String>;
    /// Every file and folder `prepare` puts in the home, relative to it. They
    /// go when the account is deleted. What `setup::copy_file` copied goes
    /// anyway, so it may be left out.
    fn brought(&self) -> &[&str];
    /// How the App starts on `home`. A sign-in asks with its own folder and
    /// no key.
    fn launch(&self, home: &Path, key: Option<AccountKey>) -> Result<AccountLaunch, String>;
    /// How the App's login command starts on `home`, when a chat starts in
    /// another way.
    fn sign_in_launch(&self, home: &Path) -> Result<AccountLaunch, String> {
        self.launch(home, None)
    }
    /// Files the login is made of, relative to the home. They are what a
    /// staged sign-in saves, and what disconnecting erases.
    fn credential_files(&self) -> &[&str];
    /// Who is signed in at `home`, by its files. An error means nobody is.
    fn identity(&self, home: &Path) -> Result<Identity, String>;
    /// Asks the App's service, before a key is saved, whose it is. An error
    /// refuses the key. `None` for an App whose service names nobody.
    fn key_owner<'a>(&'a self, _key: &'a AccountKey) -> Option<Asked<'a, Identity>> {
        None
    }
    /// Asks the App itself who is signed in at `home`. `None` for an App
    /// whose files say it all. A "signed out" is asked again before it counts.
    fn status<'a>(&'a self, _home: &'a Path, _program: &'a Program) -> Option<Asked<'a, Status>> {
        None
    }
    /// Signs `home` out with the App's own command, before anything there is
    /// erased. `None` for an App that is signed out by erasing its login.
    fn sign_out<'a>(&'a self, _home: &'a Path, _program: &'a Program) -> Option<Asked<'a, ()>> {
        None
    }
    /// Whether the page its login prints returns to a port of this machine
    /// that the login listens on. From a browser on another machine the
    /// address is pasted, and RMA takes it to that port.
    fn returns_here(&self) -> bool {
        false
    }
    /// Whether a reconnect can be checked to be the same account.
    fn identity_checked(&self) -> bool {
        true
    }
    /// Whether an update of its plugin can change how it runs while RMA does.
    fn may_change(&self) -> bool {
        false
    }
    /// Whether every added account has its own model list ([`Self::models`]).
    fn reports_models(&self) -> bool {
        false
    }
    /// The models an account can use, asked on `launch`. `None` for an App
    /// that is only asked on the person's existing sign-in.
    fn models<'a>(
        &'a self,
        _launch: &'a AccountLaunch,
        _program: &'a Program,
    ) -> Option<Asked<'a, Vec<ModelDescriptor>>> {
        None
    }
    /// Whether added accounts report their limits.
    fn reports_usage(&self) -> bool {
        false
    }
}

/// The Apps with an adapter.
#[cfg(not(test))]
const APPS: &[&str] = &[
    "codex",
    "claude",
    "grok",
    "pi",
    "opencode",
    "agy",
    "freehand",
    "hermes",
    "copilot",
    "cursor-agent",
    "kilo",
    "muse",
];
#[cfg(test)]
const APPS: &[&str] = &[
    "codex",
    "claude",
    "grok",
    "pi",
    "opencode",
    "agy",
    "freehand",
    "hermes",
    "copilot",
    "cursor-agent",
    "kilo",
    "muse",
    fixture::STAGED,
    fixture::IN_PLACE,
    fixture::ASKED,
    fixture::KEY,
];

/// The App a plugin adds, when its manifest says how it runs on accounts. Its
/// ID is a plain name (`plugins::valid_name`), so it can be a folder's.
pub(crate) fn of_plugin(spec: &HarnessSpec) -> Option<Arc<dyn AccountApp>> {
    Some(Arc::new(plugin::PluginApp::new(spec)?))
}

/// The adapter of an App that RMA itself knows. Only an ID known here, or one
/// [`of_plugin`] takes, ever becomes a folder name.
pub(crate) fn adapter(app_id: &str) -> Option<Arc<dyn AccountApp>> {
    match app_id {
        "codex" => Some(Arc::new(codex::Codex)),
        "claude" => Some(Arc::new(claude::Claude)),
        "grok" => Some(Arc::new(grok::Grok)),
        "pi" => Some(Arc::new(pi::Pi)),
        "opencode" => Some(Arc::new(opencode::OpenCode)),
        "agy" => Some(Arc::new(agy::Antigravity)),
        "freehand" => Some(Arc::new(freehand::Freehand)),
        "hermes" => Some(Arc::new(hermes::Hermes)),
        "copilot" => Some(Arc::new(copilot::Copilot)),
        "cursor-agent" => Some(Arc::new(cursor::Cursor)),
        "kilo" => Some(Arc::new(kilo::Kilo)),
        "muse" => Some(Arc::new(muse::Muse)),
        #[cfg(test)]
        other => fixture::adapter(other),
        #[cfg(not(test))]
        _ => None,
    }
}

/// The person's own home of an App: the folder `variable` names, or `folder`
/// in their home.
fn own_home(variable: &str, folder: &str) -> Option<PathBuf> {
    std::env::var_os(variable)
        .filter(|home| !home.is_empty())
        .map(PathBuf::from)
        .or_else(|| Some(openremote_harness::paths::home_dir()?.join(folder)))
}

/// A path inside an account's home, as a variable takes it.
fn worded(path: &Path) -> Result<String, String> {
    path.to_str()
        .map(str::to_owned)
        .ok_or_else(|| "The path of RMA's data folder has characters this App can't use.".into())
}

/// The program of an App that is a command on this machine.
fn cli(program: &Program) -> Result<&Resolution, String> {
    match program {
        Program::Cli(found) => Ok(found),
        _ => Err("The App is not a program on this machine.".into()),
    }
}

/// What a provider serves, out of a list that may have others.
fn served_by(provider: &str, models: Vec<ModelDescriptor>) -> Vec<ModelDescriptor> {
    let theirs = |model: &ModelDescriptor| {
        model
            .model
            .split_once('/')
            .is_some_and(|(from, _)| from == provider)
    };
    models.into_iter().filter(theirs).collect()
}

fn owned(words: &[&str]) -> Vec<String> {
    words.iter().map(ToString::to_string).collect()
}

/// An account runs without the person's setup too, so what can't be brought
/// along never keeps it from running.
fn warn(errors: Vec<String>) {
    for error in errors {
        eprintln!("warning: {error}");
    }
}

/// Every App that can have accounts, but for those of plugins.
pub(crate) fn all() -> impl Iterator<Item = Arc<dyn AccountApp>> {
    APPS.iter().filter_map(|id| adapter(id))
}

/// How the console signs an account in, and the key it asks for.
fn sign_in(login: Login) -> (AccountSignIn, Option<KeyForm>) {
    match login {
        Login::Codex => (AccountSignIn::Codex, None),
        Login::Command {
            opens_own_page: true,
            ..
        } => (AccountSignIn::OwnPage, None),
        // Pi's page returns to a port that may be taken, or be on another
        // machine than the browser. Its address is pasted then.
        Login::Command {
            pastes_code: true, ..
        }
        | Login::PiChatGpt
        | Login::Muse => (AccountSignIn::Paste, None),
        Login::Command { .. } => (AccountSignIn::Page, None),
        Login::Key(form) => (AccountSignIn::Key, Some(form)),
    }
}

/// What the console is told about an App's accounts. `reason` says why this
/// version cannot have them.
pub(crate) fn describe(
    app: &dyn AccountApp,
    supported: bool,
    reason: Option<String>,
) -> HarnessAccounts {
    let (mut sign_in, key) = sign_in(app.login());
    if app.returns_here() {
        sign_in = AccountSignIn::Paste;
    }
    HarnessAccounts {
        supported,
        caution: app.caution().map(str::to_owned),
        reason,
        sign_in,
        key,
        identity_checked: app.identity_checked(),
        models: app.reports_models(),
        usage: app.reports_usage(),
        check: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Their page returns to a port of the machine that runs the App, which a
    /// browser on another machine can't reach.
    #[test]
    fn an_address_can_be_pasted_where_the_page_returns_to_this_machine() {
        for id in ["opencode", "freehand"] {
            let app = adapter(id).unwrap();
            assert!(app.returns_here(), "{id}");
            let told = describe(app.as_ref(), true, None);
            assert_eq!(told.sign_in, AccountSignIn::Paste, "{id}");
        }
        assert!(!adapter("claude").unwrap().returns_here());
    }

    #[test]
    fn a_console_is_told_when_something_may_have_to_be_pasted() {
        let command = |opens_own_page, pastes_code| Login::Command {
            args: Vec::new(),
            opens_own_page,
            pastes_code,
        };
        for (login, said) in [
            (Login::PiChatGpt, AccountSignIn::Paste),
            (Login::Muse, AccountSignIn::Paste),
            (command(false, true), AccountSignIn::Paste),
            (command(false, false), AccountSignIn::Page),
            (command(true, false), AccountSignIn::OwnPage),
        ] {
            assert_eq!(sign_in(login).0, said);
        }
    }

    /// The console asks for an account's list when the App's row says so.
    #[test]
    fn an_app_that_says_it_lists_models_can_be_asked() {
        let nothing = Program::Cli(Resolution::Unavailable);
        let launch = AccountLaunch::default();
        for app in all() {
            let asked = app.models(&launch, &nothing).is_some();
            assert_eq!(app.reports_models(), asked, "{}", app.id());
        }
    }

    #[test]
    fn only_a_known_app_has_accounts() {
        assert!(adapter("codex").is_some());
        assert_eq!(all().count(), APPS.len());
        for unknown in ["", "..", "codex/../claude", "CODEX", "my-acp-app"] {
            assert!(adapter(unknown).is_none(), "{unknown}");
        }
    }
}

//! What RMA knows about the Apps on this machine, and how it finds out.
//!
//! Finding an App is a look at files. Knowing its version, or whether it is
//! signed in, means running it, which takes seconds when several Apps start
//! at once on a cold machine. So the two are kept apart: [`Found`] never
//! starts a program, and the daemon serves from it plus what the last run
//! learned ([`Checks`], kept in `app-checks.json`). [`run`] then asks each
//! App again behind the user, the ones they use first.
//!
//! What was learned belongs to one program path. An App updated in place
//! shows its old version until its check answers, a moment later.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::time::Duration;

use futures_util::future::BoxFuture;
use futures_util::stream::{FuturesUnordered, StreamExt};
use openremote_core::{CodexInstall, CodexInstalls, CodexKind};
use openremote_harness::Resolution;
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc::UnboundedReceiver;

use crate::freehand::FreehandTarget;
use crate::plugin_driver;
use crate::plugins::HarnessSpec;
use crate::registry::{
    probe_codex_device_login, probe_codex_version, probe_grok_signed_in, probe_opencode_signed_in,
    probe_pi_signed_in, probe_signed_in, probe_version, probe_version_within,
};

const FILE: &str = "app-checks.json";

/// How long an OpenCode install may take to say its version when there are
/// several. The answer decides whether chats work at all, so it gets far
/// longer than a version that is only shown.
const PICK_BOUND: Duration = Duration::from_secs(30);

/// How long Codex may take to say what it can sign in with: beside the other
/// Apps, and when it is asked again alone.
const CODEX_BOUND: Duration = Duration::from_secs(8);
const CODEX_ALONE: Duration = Duration::from_secs(30);

/// How long WSL may take to answer: while it is up, and when it has to boot.
const WSL_UP: Duration = Duration::from_secs(4);
const WSL_BOOT: Duration = Duration::from_secs(30);

/// The Node.js Pi would run on: checked like an App, never listed as one.
pub const NODE: &str = "node";

/// The order Apps are checked in, after the one the user last chatted with.
/// Anything not named here comes next, and the two at the end last: Freehand
/// may have to be looked for inside WSL.
const FIRST: &[&str] = &[
    "claude", "codex", "opencode", "pi", "grok", "agy", "kilo", "muse",
];
const LAST: &[&str] = &[NODE, crate::freehand::ID];

/// Said of a Codex the system will not start for RMA, beside its name.
const NOT_ALLOWED: &str = if cfg!(windows) {
    "Windows won’t let RMA run it"
} else {
    "This computer won’t let RMA run it"
};

/// Where the facts of a Codex that is not the one in use are kept.
fn spare_codex(kind: CodexKind) -> &'static str {
    match kind {
        CodexKind::DesktopApp => "codex:desktop_app",
        CodexKind::Cli => "codex:cli",
    }
}

fn codex_kind(program: &str) -> CodexKind {
    if openremote_codex::from_desktop_app(Path::new(program)) {
        CodexKind::DesktopApp
    } else {
        CodexKind::Cli
    }
}

/// What one program said about itself when it was last asked.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppFacts {
    /// The program that answered. Another install's answer is not this one's.
    pub(crate) program: String,
    pub version: Option<String>,
    pub signed_in: Option<bool>,
    /// Codex: which saved login that is about.
    pub login: Option<String>,
    pub using_api_key: bool,
    /// Codex: whether it can sign in to accounts RMA keeps apart.
    pub accounts: Option<bool>,
    /// Codex: whether it was asked since RMA started. What the last run
    /// remembered is not an answer it failed to give now.
    #[serde(skip)]
    pub(crate) asked: bool,
    /// A plugin's driver: whether it said its App can be used, and if not why.
    pub usable: bool,
    pub problem: Option<String>,
}

/// The one picked out of several OpenCode installs, and what it was picked
/// from: another install appearing asks the question again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct OpencodePick {
    among: Vec<PathBuf>,
    picked: PathBuf,
}

/// The answer of the last look for Freehand inside WSL.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct WslLook {
    binary: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Checks {
    apps: BTreeMap<String, AppFacts>,
    opencode: Option<OpencodePick>,
    freehand_in_wsl: Option<WslLook>,
    /// The Codex programs the system would not start, when another took their
    /// place: the next start goes straight to that one.
    codex_refused: Vec<PathBuf>,
    /// By App, the saved login its service refused for good. The App goes on
    /// calling itself signed in with it.
    refused_logins: BTreeMap<String, String>,
    /// Codex accounts were made on this machine, so its Codex supports them.
    /// Read from the accounts themselves, for a first run with no memory.
    #[serde(skip)]
    pub has_accounts: bool,
}

impl Checks {
    /// What the last run learned. An App that was signed out or unusable then
    /// may not be now, and saying so before asking would send the user to fix
    /// something that works: those are left unknown, and so is a Codex that
    /// could not take managed accounts.
    pub fn remembered(data_dir: &Path) -> Self {
        let mut checks: Self = std::fs::read(data_dir.join(FILE))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        checks
            .apps
            .retain(|key, facts| !key.starts_with("plugin:") || facts.usable);
        for facts in checks.apps.values_mut() {
            facts.signed_in = facts.signed_in.filter(|signed_in| *signed_in);
            facts.accounts = facts.accounts.filter(|accounts| *accounts);
        }
        checks
    }

    pub fn remember(&self, data_dir: &Path) -> std::io::Result<()> {
        let bytes = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        openremote_core::fsx::write_private(&data_dir.join(FILE), &bytes)
    }

    /// What the App said of its sign-in no longer holds.
    pub(crate) fn signed_out(&mut self, id: &str) {
        if let Some(facts) = self.apps.get_mut(id) {
            facts.signed_in = Some(false);
            facts.using_api_key = false;
        }
    }

    /// `login` is over, whatever the App says of itself until it has another.
    pub(crate) fn refuse_login(&mut self, id: &str, login: String) {
        self.refused_logins.insert(id.into(), login);
    }

    pub(crate) fn is_refused(&self, id: &str, login: &str) -> bool {
        self.refused_logins.get(id).map(String::as_str) == Some(login)
    }

    /// `login` works after all; false when it was not refused.
    pub(crate) fn accept_login(&mut self, id: &str, login: &str) -> bool {
        if !self.is_refused(id, login) {
            return false;
        }
        self.refused_logins.remove(id);
        if let Some(facts) = self.apps.get_mut(id) {
            facts.signed_in = Some(true);
        }
        true
    }

    /// Take over what `current` knows of refused logins: these answers may be
    /// from before it learned that. Returns the Apps still on such a login.
    pub(crate) fn refused_since(&mut self, current: &Self) -> Vec<String> {
        self.refused_logins.clone_from(&current.refused_logins);
        self.refused_logins
            .iter()
            .filter(|(id, login)| {
                self.apps
                    .get(*id)
                    .is_some_and(|facts| facts.login.as_ref() == Some(*login))
            })
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// Take in one answer; false when it had nothing to say.
    fn learn(&mut self, answer: Learned) -> bool {
        match answer {
            Learned::App(key, mut facts) => {
                // A Codex too busy to answer is still the one that did before.
                if key == "codex" {
                    if let Some(known) = self.codex_facts(&facts.program) {
                        facts.version = facts.version.or_else(|| known.version.clone());
                        facts.accounts = facts.accounts.or(known.accounts);
                    }
                    // The one used until now is still a Codex to go back to.
                    let before = self.apps.remove(&key);
                    if let Some(before) = before.filter(|b| b.program != facts.program) {
                        let kind = codex_kind(&before.program);
                        self.apps.insert(spare_codex(kind).into(), before);
                    }
                }
                self.apps.insert(key, facts);
            }
            Learned::Opencode(pick, mut facts) => {
                // Its sign-in is asked next; what was known stands until then.
                facts.signed_in = self
                    .facts("opencode", &facts.program)
                    .and_then(|known| known.signed_in);
                self.opencode = Some(pick);
                self.apps.insert("opencode".into(), facts);
            }
            Learned::OpencodeSignedIn(signed_in) => {
                if let Some(facts) = self.apps.get_mut("opencode") {
                    facts.signed_in = signed_in;
                }
            }
            Learned::Freehand(look, facts) => {
                self.freehand_in_wsl = Some(look);
                if let Some(facts) = facts {
                    self.apps.insert(crate::freehand::ID.into(), facts);
                }
            }
            Learned::Nothing => return false,
        }
        true
    }

    /// Pass over what the last run could not start, before Apps are looked for.
    pub fn pass_over_refused(&self) {
        for program in &self.codex_refused {
            openremote_codex::cannot_start(program);
        }
    }

    /// Take in what Codex alone said ([`ask_codex_alone`]).
    pub(crate) fn learn_codex(&mut self, facts: AppFacts) {
        self.learn(Learned::App("codex".into(), facts));
    }

    /// What this Codex said, in use or not.
    fn codex_facts(&self, program: &str) -> Option<&AppFacts> {
        self.facts("codex", program)
            .or_else(|| self.facts(spare_codex(codex_kind(program)), program))
    }

    /// The facts for `key`, when they are about this very program.
    pub(crate) fn facts(&self, key: &str, program: &str) -> Option<&AppFacts> {
        self.apps.get(key).filter(|facts| facts.program == program)
    }
}

/// How a program is named in the facts kept about it.
pub(crate) fn program(resolution: &Resolution) -> String {
    match resolution {
        Resolution::Executable(path) => path.display().to_string(),
        Resolution::NodeScript { node, script } => {
            format!("{} {}", node.display(), script.display())
        }
        Resolution::Unavailable => String::new(),
    }
}

pub(crate) fn plugin_key(spec: &HarnessSpec) -> String {
    format!("plugin:{}:{}", spec.plugin, spec.id)
}

pub(crate) fn acp_key(index: usize, id: &str) -> String {
    format!("acp:{index}:{id}")
}

/// One configured ACP App: its entry, what is wrong with it, its program.
pub(crate) struct FoundAcp {
    pub config: openremote_acp::AcpHarnessConfig,
    pub valid: Result<(), String>,
    pub resolution: Resolution,
}

/// The Apps' programs on this machine, by looking at files alone.
pub struct Found {
    pub(crate) overrides: HashMap<String, PathBuf>,
    pub(crate) claude: Resolution,
    pub(crate) codex: Resolution,
    /// Every Codex here, and the kind the user chose. None are listed when
    /// RMA was given the one to run.
    pub(crate) codex_installs: Vec<openremote_codex::Install>,
    pub(crate) codex_choice: Option<CodexKind>,
    pub(crate) grok: Resolution,
    pub(crate) pi: Resolution,
    pub(crate) agy: Resolution,
    pub(crate) kilo: Resolution,
    pub(crate) muse: Resolution,
    pub(crate) node: Resolution,
    opencode: Vec<PathBuf>,
    freehand: FreehandTarget,
    /// `wsl.exe`, when Freehand is not on Windows itself and may be in there.
    wsl: Option<PathBuf>,
    /// Whether to boot WSL to look: only when the user asked for Freehand.
    pub(crate) start_wsl: bool,
    pub(crate) plugins: Vec<HarnessSpec>,
    pub(crate) built_in_acp: Vec<crate::registry::AcpBackend>,
    pub(crate) acp: Vec<FoundAcp>,
}

impl Found {
    pub fn look(
        overrides: &HashMap<String, PathBuf>,
        plugins: &[HarnessSpec],
        acp: &[openremote_acp::AcpHarnessConfig],
        codex_choice: Option<CodexKind>,
    ) -> Self {
        let forced = |id: &str| overrides.get(id).map(PathBuf::as_path);
        // An earlier preset may have a pinned executable or environment.
        // Retain it, but never treat a different launch as the vendor App.
        let built_in_acp: Vec<_> = openremote_acp::apps::APPS
            .iter()
            .filter_map(|app| {
                let saved = acp.iter().find(|config| config.id == app.id);
                if saved.is_some_and(|config| !config.is_known_app() || config.validate().is_err())
                {
                    return None;
                }
                let mut config = app.config();
                let mut path = forced(app.id);
                if let Some(saved) = saved {
                    config.env.clone_from(&saved.env);
                    if Path::new(&saved.command).is_absolute() {
                        path = path.or(Some(Path::new(&saved.command)));
                    }
                }
                Some(crate::registry::AcpBackend {
                    config,
                    resolution: app.resolve(path),
                })
            })
            .collect();
        let freehand = crate::freehand::resolve(forced(crate::freehand::ID));
        let wsl = (!freehand.is_available() && forced(crate::freehand::ID).is_none())
            .then(crate::freehand::wsl)
            .flatten();
        Self {
            claude: openremote_claude::resolve_claude(forced("claude")),
            codex: openremote_codex::resolve_codex(forced("codex"), codex_choice),
            codex_installs: if forced("codex").is_some() {
                Vec::new()
            } else {
                openremote_codex::installs()
            },
            codex_choice,
            grok: openremote_grok::resolve_grok(forced("grok")),
            pi: openremote_pi::resolve_pi(forced("pi")),
            agy: openremote_agy::resolve_agy(forced("agy")),
            kilo: crate::kilo::resolve(forced(crate::kilo::ID)),
            muse: openremote_muse::resolve_muse(forced("muse")),
            node: crate::install::node_for_pi()
                .map_or(Resolution::Unavailable, Resolution::Executable),
            opencode: openremote_opencode::installs(forced("opencode")),
            freehand,
            wsl,
            start_wsl: false,
            plugins: plugins.to_vec(),
            // Existing config files may already use one of these ids.
            // Preserve those files and their other entries without shadowing
            // built-in Apps.
            acp: acp
                .iter()
                .filter(|config| {
                    ![crate::kilo::ID, crate::freehand::ID, "muse"].contains(&config.id.as_str())
                        && !built_in_acp.iter().any(|app| app.config.id == config.id)
                })
                .map(|config| {
                    let valid = config.validate().map_err(|err| err.to_string());
                    let resolution = match valid {
                        Ok(()) => config.resolve(forced(&config.id)),
                        Err(_) => Resolution::Unavailable,
                    };
                    FoundAcp {
                        config: config.clone(),
                        valid,
                        resolution,
                    }
                })
                .collect(),
            built_in_acp,
            overrides: overrides.clone(),
        }
    }

    pub(crate) fn has_codex(&self, kind: CodexKind) -> bool {
        self.codex_installs.iter().any(|codex| codex.kind == kind)
    }

    /// The Codexes to choose from. Only the ChatGPT app makes that a question:
    /// without it there is just the CLI.
    pub(crate) fn codex_to_choose(&self, checks: &Checks) -> Option<CodexInstalls> {
        self.has_codex(CodexKind::DesktopApp)
            .then(|| CodexInstalls {
                chosen: self.codex_choice,
                found: self
                    .codex_installs
                    .iter()
                    .map(|codex| CodexInstall {
                        kind: codex.kind,
                        version: checks
                            .codex_facts(&program(&codex.resolution))
                            .and_then(|facts| facts.version.clone()),
                        in_use: codex.resolution == self.codex,
                        problem: codex.refused.then(|| NOT_ALLOWED.into()),
                    })
                    .collect(),
            })
    }

    /// The OpenCode to run, and whether that is settled. With several
    /// installs only their versions say which one can open the shared
    /// database (openremote-opencode's resolve.rs has the reason).
    pub(crate) fn opencode(&self, checks: &Checks) -> (Resolution, bool) {
        match self.opencode.as_slice() {
            [] => (Resolution::Unavailable, true),
            [only] => (Resolution::Executable(only.clone()), true),
            [first, ..] => match &checks.opencode {
                Some(pick) if pick.among == self.opencode => {
                    (Resolution::Executable(pick.picked.clone()), true)
                }
                _ => (Resolution::Executable(first.clone()), false),
            },
        }
    }

    /// The Freehand to run, and whether that is settled: until WSL was looked
    /// into once, "not here" is not known.
    pub(crate) fn freehand(&self, checks: &Checks) -> (FreehandTarget, bool) {
        let Some(wsl) = &self.wsl else {
            return (self.freehand.clone(), true);
        };
        match &checks.freehand_in_wsl {
            Some(WslLook {
                binary: Some(binary),
            }) => (crate::freehand::in_wsl(wsl, binary), true),
            Some(WslLook { binary: None }) => (FreehandTarget::Unavailable, true),
            None => (FreehandTarget::Unavailable, false),
        }
    }

    fn is_fixture(&self, id: &str) -> bool {
        self.overrides.contains_key(id)
    }
}

enum Learned {
    App(String, AppFacts),
    Opencode(OpencodePick, AppFacts),
    OpencodeSignedIn(Option<bool>),
    Freehand(WslLook, Option<AppFacts>),
    Nothing,
}

/// Ask every found App about itself, `at_once` at a time, starting with
/// `recent`. `known` is what stands until an App has answered; `learned` hears
/// the whole after each answer. An App named on `wanted` is being waited for
/// and is asked at once. Dropping this ends the programs it started.
pub async fn run(
    found: &Found,
    known: Checks,
    recent: Option<&str>,
    at_once: usize,
    mut wanted: Option<UnboundedReceiver<String>>,
    mut learned: impl FnMut(&Checks) + Send,
) -> Checks {
    let mut asks = asks(found);
    asks.sort_by_key(|(id, _)| rank(id, recent));
    let mut waiting = VecDeque::from(asks);
    let mut running = FuturesUnordered::new();
    let mut checks = known;
    loop {
        while running.len() < at_once.max(1) {
            let Some((_, ask)) = waiting.pop_front() else {
                break;
            };
            running.push(ask);
        }
        if running.is_empty() {
            return checks;
        }
        let answer = tokio::select! {
            Some(answer) = running.next() => answer,
            id = next_wanted(&mut wanted) => {
                let at = waiting.iter().position(|(ask, _)| *ask == id);
                if let Some((_, ask)) = at.and_then(|at| waiting.remove(at)) {
                    running.push(ask);
                }
                continue;
            }
        };
        if let Learned::Opencode(pick, _) = &answer {
            let picked = Resolution::Executable(pick.picked.clone());
            let ask: BoxFuture<'_, Learned> = Box::pin(async move {
                Learned::OpencodeSignedIn(probe_opencode_signed_in(&picked).await)
            });
            waiting.push_front(("opencode", ask));
        }
        if checks.learn(answer) {
            learned(&checks);
        }
    }
}

/// The next App somebody waits for; never, once nobody can ask any more.
async fn next_wanted(wanted: &mut Option<UnboundedReceiver<String>>) -> String {
    if let Some(ids) = wanted {
        if let Some(id) = ids.recv().await {
            return id;
        }
    }
    *wanted = None;
    std::future::pending().await
}

fn rank(id: &str, recent: Option<&str>) -> usize {
    if recent == Some(id) {
        return 0;
    }
    if let Some(at) = FIRST.iter().position(|first| *first == id) {
        return 1 + at;
    }
    let last = LAST.iter().position(|last| *last == id);
    1 + FIRST.len() + last.map_or(0, |at| 1 + at)
}

/// Which App an ask is about, for the order, and the ask itself.
type Ask<'a> = (&'a str, BoxFuture<'a, Learned>);

fn asks(found: &Found) -> Vec<Ask<'_>> {
    let mut asks: Vec<Ask<'_>> = Vec::new();
    for (id, resolution) in [
        ("claude", &found.claude),
        ("codex", &found.codex),
        ("grok", &found.grok),
        ("pi", &found.pi),
        ("agy", &found.agy),
        (crate::kilo::ID, &found.kilo),
        ("muse", &found.muse),
        (NODE, &found.node),
    ] {
        if resolution.is_available() {
            let fixture = found.is_fixture(id);
            asks.push((id, Box::pin(ask_program(id, resolution, fixture))));
        }
    }
    for app in &found.built_in_acp {
        let id = app.config.id.as_str();
        if app.resolution.is_available() && !found.is_fixture(id) {
            asks.push((id, Box::pin(ask_program(id, &app.resolution, false))));
        }
    }
    for codex in &found.codex_installs {
        // One that was refused is tried again here, so that it comes back by
        // itself once the system lets it start.
        if codex.resolution != found.codex {
            let id = spare_codex(codex.kind);
            asks.push((id, Box::pin(ask_spare_codex(id, &codex.resolution))));
        }
    }
    if !found.opencode.is_empty() {
        asks.push(("opencode", Box::pin(ask_opencode(&found.opencode))));
    }
    asks.push((crate::freehand::ID, Box::pin(ask_freehand(found))));
    for spec in &found.plugins {
        asks.push((&spec.id, Box::pin(ask_plugin(spec))));
    }
    for (index, acp) in found.acp.iter().enumerate() {
        if acp.resolution.is_available() {
            asks.push((
                &acp.config.id,
                Box::pin(async move {
                    let facts = AppFacts {
                        program: program(&acp.resolution),
                        version: probe_version(&acp.resolution).await,
                        ..AppFacts::default()
                    };
                    Learned::App(acp_key(index, &acp.config.id), facts)
                }),
            ));
        }
    }
    asks
}

async fn ask_program(id: &str, resolution: &Resolution, fixture: bool) -> Learned {
    let mut facts = AppFacts {
        program: program(resolution),
        ..AppFacts::default()
    };
    match id {
        "claude" => {
            (facts.version, facts.signed_in) = tokio::join!(
                probe_version(resolution),
                probe_signed_in(resolution, &["auth", "status"]),
            );
        }
        "codex" => {
            facts.asked = true;
            (facts.version, facts.signed_in, facts.accounts) = tokio::join!(
                probe_version(resolution),
                probe_signed_in(resolution, &["login", "status"]),
                probe_codex_device_login(resolution, fixture, CODEX_BOUND),
            );
            settle_codex_login(resolution, fixture, &mut facts).await;
        }
        "grok" => {
            facts.version = probe_version(resolution).await;
            facts.signed_in = probe_grok_signed_in(facts.version.as_deref());
            // This one can run `reg query`, and waits for it.
            facts.using_api_key = tokio::task::spawn_blocking(openremote_grok::auth::using_api_key)
                .await
                .unwrap_or(false);
        }
        "pi" => {
            facts.version = probe_version(resolution).await;
            facts.signed_in = probe_pi_signed_in(resolution, fixture);
        }
        "muse" => {
            let account = async {
                if fixture {
                    return None;
                }
                openremote_muse::account(resolution, None).await.ok()
            };
            let (version, account) = tokio::join!(probe_version(resolution), account);
            facts.version = version;
            if let Some(account) = account {
                use openremote_muse::SignIn;
                facts.signed_in = Some(account.sign_in != SignIn::Out);
                facts.using_api_key = matches!(account.sign_in, SignIn::Key | SignIn::EnvKey);
            }
        }
        // Antigravity and Kilo have no status command: unknown, not a
        // guessed sign-in.
        _ => facts.version = probe_version(resolution).await,
    }
    Learned::App(id.to_string(), facts)
}

async fn settle_codex_login(resolution: &Resolution, fixture: bool, facts: &mut AppFacts) {
    if fixture {
        return;
    }
    facts.login = openremote_codex::own_home().and_then(|home| openremote_codex::login_mark(&home));
    // Its "not logged in" is also what it says when its config needs no
    // login, so Codex itself is asked before the user is.
    if facts.signed_in == Some(false) {
        if let Ok(signed_in) = openremote_codex::signed_in(resolution).await {
            facts.signed_in = signed_in;
        }
    }
}

/// Ask the Codex that was just chosen about itself, and no other App.
pub(crate) async fn ask_codex(found: &Found, checks: &mut Checks) {
    if found.codex.is_available() {
        let answer = ask_program("codex", &found.codex, found.is_fixture("codex")).await;
        checks.learn(answer);
    }
}

/// The version of a Codex that is not in use, and whether it starts at all.
async fn ask_spare_codex(id: &'static str, resolution: &Resolution) -> Learned {
    let Some(version) = probe_codex_version(resolution, CODEX_BOUND).await else {
        return Learned::Nothing;
    };
    let facts = AppFacts {
        program: program(resolution),
        version: Some(version),
        ..AppFacts::default()
    };
    Learned::App(id.into(), facts)
}

/// Ask a Codex that gave no answer once more: one question at a time, each
/// with far longer than the first time. The first start of a new Codex can
/// take that long while the system scans it.
pub(crate) async fn ask_codex_alone(found: &Found) -> AppFacts {
    let codex = &found.codex;
    let fixture = found.is_fixture("codex");
    let mut facts = AppFacts {
        program: program(codex),
        asked: true,
        ..AppFacts::default()
    };
    facts.accounts = probe_codex_device_login(codex, fixture, CODEX_ALONE).await;
    // Still silent: the other questions would only wait as long again.
    if facts.accounts.is_none() {
        return facts;
    }
    facts.version = probe_version_within(codex, CODEX_ALONE)
        .await
        .ok()
        .flatten();
    facts.signed_in = probe_signed_in(codex, &["login", "status"]).await;
    settle_codex_login(codex, fixture, &mut facts).await;
    facts
}

/// Go on to the next Codex while the system will not start the one found, and
/// ask that one. True when `found` and `checks` say something else of the
/// Codexes here now.
pub(crate) async fn leave_refused_codex(found: &mut Found, checks: &mut Checks) -> bool {
    let mut moved = false;
    while let Resolution::Executable(path) = &found.codex {
        if found.is_fixture("codex") || !openremote_codex::that_cannot_start().contains(path) {
            break;
        }
        found.codex = openremote_codex::resolve_codex(None, found.codex_choice);
        moved = true;
        if found.codex.is_available() {
            let facts = ask_codex_alone(found).await;
            checks.learn_codex(facts);
        }
    }
    if !found.is_fixture("codex") {
        let installs = openremote_codex::installs();
        moved |= installs != found.codex_installs;
        found.codex_installs = installs;
    }
    // With no other Codex the next start tries them all once more.
    checks.codex_refused = if found.codex.is_available() {
        openremote_codex::that_cannot_start()
    } else {
        Vec::new()
    };
    moved
}

/// Which OpenCode to run and its version. Whether it is signed in is asked
/// after this: a chat waits for the pick, not for that.
async fn ask_opencode(installs: &[PathBuf]) -> Learned {
    let mut asked = Vec::new();
    for path in installs {
        let install = Resolution::Executable(path.clone());
        asked.push(async move { probe_version_within(&install, PICK_BOUND).await });
    }
    let mut versions = Vec::new();
    for answer in futures_util::future::join_all(asked).await {
        match answer {
            Ok(version) => versions.push(version),
            // Silence is not an old version: picking without this install
            // could settle on one that cannot open the shared database.
            Err(_) if installs.len() > 1 => return Learned::Nothing,
            Err(_) => versions.push(None),
        }
    }
    let best = openremote_opencode::newest(&versions);
    let facts = AppFacts {
        program: program(&Resolution::Executable(installs[best].clone())),
        version: versions[best].clone(),
        ..AppFacts::default()
    };
    let pick = OpencodePick {
        among: installs.to_vec(),
        picked: installs[best].clone(),
    };
    Learned::Opencode(pick, facts)
}

/// WSL is a whole virtual machine, and RMA does not boot one to see whether
/// an App might be inside: it is looked into while it is up, and what was seen
/// then stands until the next time. Only a user asking for Freehand itself is
/// worth the boot (`Found::start_wsl`).
async fn ask_freehand(found: &Found) -> Learned {
    if let Some(wsl) = &found.wsl {
        if !found.start_wsl && !crate::freehand::wsl_is_running(wsl).await {
            return Learned::Nothing;
        }
        let limit = if found.start_wsl { WSL_BOOT } else { WSL_UP };
        let Some(binary) = crate::freehand::look_in_wsl(wsl, limit).await else {
            return Learned::Nothing;
        };
        let facts = match &binary {
            Some(binary) => Some(freehand_facts(&crate::freehand::in_wsl(wsl, binary)).await),
            None => None,
        };
        return Learned::Freehand(WslLook { binary }, facts);
    }
    if !found.freehand.is_available() {
        return Learned::Nothing;
    }
    let mut facts = freehand_facts(&found.freehand).await;
    if found.is_fixture(crate::freehand::ID) {
        facts.signed_in = None;
        facts.using_api_key = false;
    }
    Learned::App(crate::freehand::ID.into(), facts)
}

async fn freehand_facts(target: &FreehandTarget) -> AppFacts {
    let (version, (signed_in, using_api_key)) = tokio::join!(
        crate::freehand::probe_version(target),
        crate::freehand::probe_status(target),
    );
    AppFacts {
        program: target.display_path().unwrap_or_default(),
        version,
        signed_in,
        using_api_key,
        ..AppFacts::default()
    }
}

async fn ask_plugin(spec: &HarnessSpec) -> Learned {
    let answer = plugin_driver::probe(spec).await;
    let facts = AppFacts {
        program: spec.driver.display().to_string(),
        version: answer.version,
        signed_in: answer.signed_in,
        usable: answer.available,
        problem: answer.reason,
        ..AppFacts::default()
    };
    Learned::App(plugin_key(spec), facts)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(opencode: &[&str], wsl: bool) -> Found {
        Found {
            overrides: HashMap::new(),
            claude: Resolution::Unavailable,
            codex: Resolution::Unavailable,
            codex_installs: Vec::new(),
            codex_choice: None,
            grok: Resolution::Unavailable,
            pi: Resolution::Unavailable,
            agy: Resolution::Unavailable,
            kilo: Resolution::Unavailable,
            muse: Resolution::Unavailable,
            node: Resolution::Unavailable,
            opencode: opencode.iter().map(PathBuf::from).collect(),
            freehand: FreehandTarget::Unavailable,
            wsl: wsl.then(|| PathBuf::from("wsl.exe")),
            start_wsl: false,
            plugins: Vec::new(),
            built_in_acp: Vec::new(),
            acp: Vec::new(),
        }
    }

    #[test]
    fn the_last_used_app_is_checked_first_and_wsl_last() {
        let mut ids = vec!["freehand", "node", "sample", "grok", "claude", "codex"];
        ids.sort_by_key(|id| rank(id, Some("grok")));
        assert_eq!(
            ids,
            ["grok", "claude", "codex", "sample", "node", "freehand"]
        );
        // A plugin App the user last chatted with goes first as well.
        assert_eq!(rank("sample", Some("sample")), 0);
    }

    #[test]
    fn memory_never_says_signed_out_or_broken() {
        let dir = tempfile::tempdir().unwrap();
        let facts = |signed_in, usable| AppFacts {
            program: "p".into(),
            version: Some("1.2.3".into()),
            signed_in: Some(signed_in),
            usable,
            accounts: Some(signed_in),
            ..AppFacts::default()
        };
        let mut checks = Checks::default();
        checks.apps.insert("claude".into(), facts(true, false));
        checks.apps.insert("codex".into(), facts(false, false));
        checks.apps.insert("plugin:a@m:a".into(), facts(true, true));
        checks
            .apps
            .insert("plugin:b@m:b".into(), facts(true, false));
        checks.remember(dir.path()).unwrap();

        let back = Checks::remembered(dir.path());
        assert_eq!(back.facts("claude", "p").unwrap().signed_in, Some(true));
        let codex = back.facts("codex", "p").unwrap();
        assert_eq!(codex.signed_in, None);
        assert_eq!(codex.accounts, None);
        assert_eq!(back.facts("claude", "p").unwrap().accounts, Some(true));
        assert_eq!(codex.version.as_deref(), Some("1.2.3"));
        assert!(back.facts("plugin:a@m:a", "p").is_some());
        assert!(back.facts("plugin:b@m:b", "p").is_none());
        // Another program's facts are not this one's.
        assert!(back.facts("claude", "elsewhere").is_none());
    }

    const APP: &str = r"C:\Program Files\WindowsApps\OpenAI.Codex_1_x64__x\app\codex.exe";

    fn both_codexes(chosen: Option<CodexKind>, in_use: &str, refused: &str) -> Found {
        let install = |kind, program: &str| openremote_codex::Install {
            kind,
            resolution: Resolution::Executable(program.into()),
            refused: program == refused,
        };
        Found {
            codex: Resolution::Executable(in_use.into()),
            codex_installs: vec![
                install(CodexKind::DesktopApp, APP),
                install(CodexKind::Cli, "cli"),
            ],
            codex_choice: chosen,
            ..found(&[], false)
        }
    }

    fn codex_said(program: &str, version: &str) -> AppFacts {
        AppFacts {
            program: program.into(),
            version: Some(version.into()),
            accounts: Some(true),
            asked: true,
            ..AppFacts::default()
        }
    }

    #[test]
    fn there_is_a_codex_to_choose_only_beside_the_chatgpt_app() {
        let checks = Checks::default();
        let mut found = both_codexes(None, APP, "");
        assert!(found.codex_to_choose(&checks).is_some());
        found.codex_installs.remove(0);
        assert!(found.codex_to_choose(&checks).is_none());
        // The app alone: the CLI can still be added.
        let mut found = both_codexes(None, APP, "");
        found.codex_installs.pop();
        assert_eq!(found.codex_to_choose(&checks).unwrap().found.len(), 1);
    }

    #[test]
    fn a_switch_keeps_what_the_other_codex_said() {
        let mut checks = Checks::default();
        checks.learn_codex(codex_said(APP, "2.0.0"));
        checks.learn_codex(codex_said("cli", "1.0.0"));
        let shown = |found: &Found, checks: &Checks| {
            let rows = found.codex_to_choose(checks).unwrap().found;
            rows.into_iter()
                .map(|row| (row.version.unwrap(), row.in_use, row.problem.is_some()))
                .collect::<Vec<_>>()
        };
        let found = both_codexes(Some(CodexKind::Cli), "cli", "");
        assert_eq!(
            shown(&found, &checks),
            [
                ("2.0.0".into(), false, false),
                ("1.0.0".into(), true, false)
            ]
        );
        // Chosen and refused: the other one is in use, and the row says why.
        let found = both_codexes(Some(CodexKind::Cli), APP, "cli");
        let choice = found.codex_to_choose(&checks).unwrap();
        assert_eq!(choice.chosen, Some(CodexKind::Cli));
        assert_eq!(
            shown(&found, &checks),
            [("2.0.0".into(), true, false), ("1.0.0".into(), false, true)]
        );
        // Back again, and silent: it is still the one that answered before.
        checks.learn_codex(AppFacts {
            version: None,
            accounts: None,
            ..codex_said(APP, "")
        });
        let back = checks.facts("codex", APP).unwrap();
        assert_eq!(back.version.as_deref(), Some("2.0.0"));
        assert_eq!(back.accounts, Some(true));
    }

    #[test]
    fn a_silent_codex_keeps_what_it_said_before() {
        let said = |program: &str, version: Option<&str>, accounts| AppFacts {
            program: program.into(),
            version: version.map(str::to_owned),
            accounts,
            asked: true,
            ..AppFacts::default()
        };
        let mut checks = Checks::default();
        checks.learn_codex(said("p", Some("1.0.0"), Some(true)));
        checks.learn_codex(said("p", None, None));
        let kept = checks.facts("codex", "p").unwrap();
        assert_eq!(kept.version.as_deref(), Some("1.0.0"));
        assert_eq!(kept.accounts, Some(true));
        // A real answer counts, also when it is a no.
        checks.learn_codex(said("p", Some("0.9.0"), Some(false)));
        let now = checks.facts("codex", "p").unwrap();
        assert_eq!(now.version.as_deref(), Some("0.9.0"));
        assert_eq!(now.accounts, Some(false));
        // Another Codex has to speak for itself.
        checks.learn_codex(said("q", None, None));
        let other = checks.facts("codex", "q").unwrap();
        assert_eq!((other.version.as_deref(), other.accounts), (None, None));

        // After a restart it was not asked yet.
        let dir = tempfile::tempdir().unwrap();
        checks.remember(dir.path()).unwrap();
        let back = Checks::remembered(dir.path());
        assert!(!back.facts("codex", "q").unwrap().asked);
    }

    #[test]
    fn a_refused_login_stays_refused_until_there_is_another() {
        let asked = |login: &str| {
            let mut checks = Checks::default();
            checks.learn(Learned::App(
                "codex".into(),
                AppFacts {
                    program: "p".into(),
                    signed_in: Some(true),
                    login: Some(login.into()),
                    ..AppFacts::default()
                },
            ));
            checks
        };
        let mut now = asked("one");
        now.refuse_login("codex", "one".into());

        // The App says "logged in" again, of the same login.
        assert_eq!(asked("one").refused_since(&now), ["codex"]);
        // Signed in again, outside RMA or in it.
        assert!(asked("two").refused_since(&now).is_empty());

        // It outlives a restart.
        let dir = tempfile::tempdir().unwrap();
        now.remember(dir.path()).unwrap();
        let mut back = Checks::remembered(dir.path());
        assert_eq!(asked("one").refused_since(&back), ["codex"]);

        // The service takes it after all.
        assert!(!back.accept_login("codex", "two"));
        assert!(back.accept_login("codex", "one"));
        assert!(asked("one").refused_since(&back).is_empty());
        assert_eq!(back.facts("codex", "p").unwrap().signed_in, Some(true));
    }

    #[test]
    fn an_unreadable_memory_is_no_memory() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(Checks::remembered(dir.path()), Checks::default());
        std::fs::write(dir.path().join(FILE), b"{not json").unwrap();
        assert_eq!(Checks::remembered(dir.path()), Checks::default());
    }

    #[test]
    fn one_opencode_is_settled_and_several_wait_for_their_versions() {
        let none = Checks::default();
        assert!(found(&["a"], false).opencode(&none).1);
        let two = found(&["a", "b"], false);
        assert!(!two.opencode(&none).1);
        let picked = Checks {
            opencode: Some(OpencodePick {
                among: vec!["a".into(), "b".into()],
                picked: "b".into(),
            }),
            ..Checks::default()
        };
        assert_eq!(
            two.opencode(&picked),
            (Resolution::Executable("b".into()), true)
        );
        // A third install may be newer than the remembered pick.
        assert!(!found(&["a", "b", "c"], false).opencode(&picked).1);
    }

    #[test]
    fn a_new_opencode_answer_keeps_the_sign_in_until_it_is_asked() {
        let answer = |program: &str| {
            Learned::Opencode(
                OpencodePick {
                    among: vec![program.into()],
                    picked: program.into(),
                },
                AppFacts {
                    program: program.into(),
                    version: Some("2.0.0".into()),
                    ..AppFacts::default()
                },
            )
        };
        let mut checks = Checks::default();
        assert!(checks.learn(answer("a")));
        assert!(checks.learn(Learned::OpencodeSignedIn(Some(true))));
        assert!(checks.learn(answer("a")));
        assert_eq!(checks.facts("opencode", "a").unwrap().signed_in, Some(true));
        // Another install's sign-in is not this one's.
        assert!(checks.learn(answer("b")));
        assert_eq!(checks.facts("opencode", "b").unwrap().signed_in, None);
        assert!(!checks.learn(Learned::Nothing));
    }

    #[test]
    fn freehand_is_only_missing_once_wsl_was_looked_into() {
        let none = Checks::default();
        assert!(!found(&[], true).freehand(&none).1);
        assert!(found(&[], false).freehand(&none).1);
        let looked = Checks {
            freehand_in_wsl: Some(WslLook { binary: None }),
            ..Checks::default()
        };
        assert!(found(&[], true).freehand(&looked).1);
    }
}

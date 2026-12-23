//! Hooks: a process plugin that declares `contributes.hooks` is asked before a
//! chat's message goes to its App (`chat/turn_start`, and may add context to
//! it) and told when the turn closes (`chat/turn_end`). Both carry the
//! transcript's own words, never what RMA or another plugin added on the way.
//!
//! `chat/session_start` asks what the agent should know as its conversation
//! begins, and again once the App has shortened it. `chat/tool_start` and
//! `chat/tool_end` ask about each tool call: a plugin may stop it, or change
//! what the agent reads of its result. No answer always means "go on".
//!
//! Nobody waits for `chat/turn_end`, `chat/deleted` and `chat/rewound`, and
//! none of them may be lost: they go through the outbox (`outbox`).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use futures_util::FutureExt;
use futures_util::future::{BoxFuture, join_all};
use openremote_core::{EventPayload, MessageRole, Origin, Session, SessionId};
use serde_json::{Value, json};

use super::outbox::{ChatFacts, Ended, TurnKind};
use super::{Active, PluginRuntime, hears, manifest, scope};
use crate::supervisor::{
    HookInput, HookKind, HookRoom, Supervisor, ToolMoment, ToolPhase, TurnEnd, TurnHooks,
    TurnOpening, Undo, lock_recovering, tells_of_tools,
};

/// All plugins together have this long before a message goes without them.
const START_TIME: Duration = Duration::from_secs(8);
/// All plugins together have this long over one tool call. Less than the App
/// gives the program that asks.
const TOOL_TIME: Duration = Duration::from_secs(6);
/// One plugin's share of a message, in characters.
const PLUGIN_CONTEXT: usize = 4_000;
/// The most of one side of a turn a plugin is handed, in characters.
const SIDE_CHARS: usize = 100_000;

tokio::task_local! {
    /// The plugin whose own call is sending a message: it is waiting for the
    /// answer, so it is not asked about that message.
    pub(super) static ASKING: String;
}

impl PluginRuntime {
    /// Whether any plugin that is on hears one of `hooks`, before anything
    /// costly is looked at.
    fn anyone_hears(&self, hooks: &[&str]) -> bool {
        lock_recovering(&self.store)
            .installed_plugins()
            .iter()
            .any(|p| p.enabled && hooks.iter().any(|hook| hears(p, hook)))
    }

    /// The plugins to tell that a chat went, or a part of it, and the chat as
    /// each knows it. On or off, and whatever the integration level: what they
    /// kept of the chat is theirs to drop. Those told of it here count
    /// although the chat has moved or its folder is gone; the rest, when it
    /// runs here and they ride it.
    fn kept_by(&self, id: &SessionId, hook: &str) -> Vec<(String, ChatFacts)> {
        let (plugins, here) = {
            let store = lock_recovering(&self.store);
            let plugins: Vec<_> = store
                .installed_plugins()
                .into_iter()
                .filter(|p| hears(p, hook))
                .map(|p| (p.id(), p.scope, p.project))
                .collect();
            if plugins.is_empty() {
                return Vec::new();
            }
            let session = store.session(id).ok().filter(|s| store.executes_here(s));
            let here = session.map(|session| {
                let workspace = session.workspace.as_deref();
                let project = workspace.and_then(|w| scope::project_of(&store, w));
                (facts(session), project)
            });
            (plugins, here)
        };
        let chat = id.to_string();
        plugins
            .into_iter()
            .filter_map(|(plugin, scope, project)| {
                let told = self.outbox.told_of(&plugin, &chat);
                let rides = here
                    .as_ref()
                    .filter(|(_, chat_project)| scope::rides(scope, project, *chat_project));
                let now = here.as_ref().filter(|_| told.is_some()).or(rides);
                let facts = now.map(|(facts, _)| facts.clone()).or(told)?;
                Some((plugin, facts))
            })
            .collect()
    }
}

/// A chat of RMA's as plugins are told it.
fn facts(session: &Session) -> ChatFacts {
    ChatFacts {
        id: session.id.to_string(),
        workspace: session.workspace.clone(),
        harness: session.harness.clone(),
        model: session.model.clone(),
        terminal: false,
    }
}

impl HookKind {
    /// The hook a plugin must declare to be told of this kind at all.
    fn asked_for_by(&self) -> Option<&'static str> {
        match self {
            Self::Message => None,
            Self::Command { .. } => Some(manifest::TURN_COMMAND),
            Self::Steer => Some(manifest::TURN_STEER),
            Self::Answer { .. } => Some(manifest::TURN_ANSWER),
        }
    }

    fn word(&self) -> &'static str {
        match self {
            Self::Message => "message",
            Self::Command { .. } => "command",
            Self::Steer => "steer",
            Self::Answer { .. } => "answer",
        }
    }
}

pub struct DaemonTurnHooks {
    runtime: Weak<PluginRuntime>,
    supervisor: Weak<Supervisor>,
    told: Arc<Mutex<HashMap<SessionId, ChatTold>>>,
    /// The turn each chat has open.
    open: Mutex<HashMap<SessionId, OpenTurn>>,
}

struct OpenTurn {
    turn: u64,
    kind: TurnKind,
    continued: Option<String>,
}

/// What a chat's agent has been told as its conversation began.
#[derive(Default)]
struct ChatTold {
    /// How often the App has shortened the conversation.
    compactions: u64,
    /// The plugins whose opening words the agent has.
    plugins: HashMap<String, Told>,
    /// The words in a message that has not reached the App yet.
    offered: Vec<Offer>,
    /// The App's name for a conversation this chat has left. The App may
    /// name the new one only after the first message to it.
    left: Option<String>,
    /// A tool's result is being given the words now: its neighbours, which
    /// end at the same moment, go without.
    claimed: bool,
}

/// The conversation a plugin's opening words went into.
struct Told {
    /// The App's own name for it; None until the App said one.
    conversation: Option<String>,
    compactions: u64,
}

/// A plugin that has answered with its opening words, and how often the
/// conversation had been shortened when it was asked.
struct Offer {
    plugin: String,
    compactions: u64,
}

impl ChatTold {
    /// Why a plugin is to open this conversation, or None when it has.
    fn source(
        &self,
        plugin: &str,
        conversation: Option<&str>,
        first: bool,
    ) -> Option<&'static str> {
        match self.plugins.get(plugin) {
            None if first => Some("startup"),
            None => Some("resume"),
            Some(told) if told.compactions < self.compactions => Some("compact"),
            Some(told) => match (told.conversation.as_deref(), conversation) {
                (Some(old), Some(new)) if old != new => Some("clear"),
                _ => None,
            },
        }
    }

    /// The words reached the agent.
    fn settle(&mut self, offers: Vec<Offer>, conversation: Option<&str>) {
        // Still the old name: `began` brings the new one.
        let conversation = conversation.filter(|name| self.left.as_deref() != Some(name));
        for offer in offers {
            self.plugins.insert(
                offer.plugin,
                Told {
                    conversation: conversation.map(String::from),
                    compactions: offer.compactions,
                },
            );
        }
    }
}

/// Holds a chat's opening words for one tool result, however that call ends.
struct Claim(Arc<Mutex<HashMap<SessionId, ChatTold>>>, SessionId);

impl Drop for Claim {
    fn drop(&mut self) {
        if let Some(chat) = lock_recovering(&self.0).get_mut(&self.1) {
            chat.claimed = false;
        }
    }
}

/// A plugin that is to open a chat's conversation, and why.
struct Opening {
    plugin: Active,
    source: &'static str,
    compactions: u64,
}

impl DaemonTurnHooks {
    pub fn new(runtime: Weak<PluginRuntime>, supervisor: Weak<Supervisor>) -> Self {
        Self {
            runtime,
            supervisor,
            told: Arc::default(),
            open: Mutex::default(),
        }
    }

    /// The plugins whose opening words this chat's conversation lacks.
    fn openings(&self, id: &SessionId) -> Vec<Opening> {
        let Some((active, _)) = self.listening(id, manifest::SESSION_START) else {
            return Vec::new();
        };
        let Some(session) = self.supervisor.upgrade().and_then(|s| s.session(id).ok()) else {
            return Vec::new();
        };
        let mut told = lock_recovering(&self.told);
        let chat = told.entry(*id).or_default();
        let conversation = session.harness_session_ref.as_deref();
        active
            .into_iter()
            .filter_map(|plugin| {
                let source =
                    chat.source(&plugin.plugin.id(), conversation, session.next_turn <= 1)?;
                Some(Opening {
                    plugin,
                    source,
                    compactions: chat.compactions,
                })
            })
            .collect()
    }

    /// The opening words that go with a tool's result: a conversation
    /// shortened in the middle of a turn has no message coming to carry them.
    /// One result takes them, and none of a subagent's, which is another
    /// conversation.
    fn claim(&self, id: &SessionId, call: &ToolMoment) -> Option<(Vec<Opening>, Claim)> {
        if call.phase == ToolPhase::Start || !call.tool["agent"].is_null() {
            return None;
        }
        let mut due = self.openings(id);
        due.retain(|o| o.source == "compact");
        if due.is_empty() {
            return None;
        }
        let mut told = lock_recovering(&self.told);
        let chat = told.get_mut(id).filter(|chat| !chat.claimed)?;
        // Another result may have taken them since.
        due.retain(|o| chat.source(&o.plugin.plugin.id(), None, false) == Some("compact"));
        if due.is_empty() {
            return None;
        }
        chat.claimed = true;
        Some((due, Claim(self.told.clone(), *id)))
    }

    /// The plugins that ride this chat and declared `hook`, and the chat as
    /// they are told it.
    fn listening(&self, id: &SessionId, hook: &str) -> Option<(Vec<Active>, ChatFacts)> {
        self.hearing(id, &[hook])
    }

    /// The same, for those that declared any of `hooks`.
    fn hearing(&self, id: &SessionId, hooks: &[&str]) -> Option<(Vec<Active>, ChatFacts)> {
        let runtime = self.runtime.upgrade()?;
        let supervisor = self.supervisor.upgrade()?;
        if !runtime.anyone_hears(hooks) || supervisor.integration_level().is_direct() {
            return None;
        }
        let session = supervisor.session(id).ok()?;
        // Words about tools are for an agent that has them.
        let with_tools = |hook: &str| {
            matches!(
                hook,
                manifest::SESSION_START | manifest::TOOL_START | manifest::TOOL_END
            )
        };
        if hooks.iter().any(|hook| with_tools(hook))
            && !tells_of_tools(&session.harness, session.app_account_id.is_some())
        {
            return None;
        }
        let asks = |hook: &str| matches!(hook, manifest::TURN_START | manifest::SESSION_START);
        let asking = |a: &Active| ASKING.try_with(|id| *id == a.plugin.id()).unwrap_or(false);
        let active: Vec<Active> = runtime
            .active(session.workspace.as_deref())
            .into_iter()
            .filter(|a| {
                let mut declared = hooks.iter().filter(|hook| hears(&a.plugin, hook));
                declared.any(|hook| !(asks(hook) && asking(a)))
            })
            .collect();
        (!active.is_empty()).then(|| (active, facts(&session)))
    }

    /// Those of `turn_start` that want input of this kind.
    fn starting(&self, id: &SessionId, kind: &HookKind) -> Option<(Vec<Active>, ChatFacts)> {
        let (mut active, chat) = self.listening(id, manifest::TURN_START)?;
        if let Some(hook) = kind.asked_for_by() {
            active.retain(|a| hears(&a.plugin, hook));
        }
        (!active.is_empty()).then_some((active, chat))
    }
}

/// Ask one plugin. Its own task: a program still starting when the time is up
/// carries on, and is ready for the next call. Any failure is no answer.
async fn ask(
    runtime: &Arc<PluginRuntime>,
    plugin: &Active,
    hook: &'static str,
    params: Value,
    limit: Duration,
) -> Option<Value> {
    let (runtime, id) = (runtime.clone(), plugin.plugin.id());
    let task = tokio::spawn(async move { runtime.hook(&id, hook, params, limit).await });
    let name = &plugin.plugin.name;
    match tokio::time::timeout(limit, task).await {
        Ok(Ok(Ok(reply))) => Some(reply),
        Ok(Ok(Err(why))) => {
            eprintln!("plugin {name}: {hook}: {why}");
            None
        }
        _ => {
            eprintln!("plugin {name}: {hook} gave no answer in time");
            None
        }
    }
}

/// The words a reply gives under `key`.
fn words(reply: &Value, key: &str) -> Option<String> {
    reply.get(key).and_then(Value::as_str).map(String::from)
}

/// Ask the plugins to open the conversation: their words, and who gave an
/// answer, which counts only once it has reached the agent.
async fn open(
    runtime: &Arc<PluginRuntime>,
    chat: &ChatFacts,
    openings: Vec<Opening>,
    limit: Duration,
) -> (Vec<(String, String)>, Vec<Offer>) {
    let asked = openings.into_iter().map(|opening| async move {
        let params = json!({"chat": chat, "source": opening.source});
        let hook = manifest::SESSION_START;
        let reply = ask(runtime, &opening.plugin, hook, params, limit).await?;
        let offer = Offer {
            plugin: opening.plugin.plugin.id(),
            compactions: opening.compactions,
        };
        let said = words(&reply, "context").map(|c| (opening.plugin.plugin.name.clone(), c));
        Some((said, offer))
    });
    let (said, offers): (Vec<_>, Vec<_>) = join_all(asked).await.into_iter().flatten().unzip();
    (said.into_iter().flatten().collect(), offers)
}

impl TurnHooks for DaemonTurnHooks {
    fn wants_start(&self, id: &SessionId, kind: &HookKind) -> bool {
        self.starting(id, kind).is_some()
            || (matches!(kind, HookKind::Message) && !self.openings(id).is_empty())
    }

    fn wants_tools(&self, id: &SessionId) -> bool {
        self.listening(id, manifest::TOOL_START).is_some()
            || self.listening(id, manifest::TOOL_END).is_some()
    }

    fn reading_tools(&self, id: &SessionId) -> Vec<String> {
        let session = self.supervisor.upgrade().and_then(|s| s.session(id).ok());
        let (Some(runtime), Some(session)) = (self.runtime.upgrade(), session) else {
            return Vec::new();
        };
        let workspace = session.workspace.as_deref().map(std::path::Path::new);
        runtime
            .tool_listing(workspace, &session.harness)
            .iter()
            .filter(|tool| tool["annotations"]["readOnlyHint"] == true)
            .filter_map(|tool| words(tool, "name"))
            .collect()
    }

    fn compacted(&self, id: &SessionId) {
        lock_recovering(&self.told)
            .entry(*id)
            .or_default()
            .compactions += 1;
    }

    fn settled(&self, id: &SessionId, delivered: bool) {
        let mut told = lock_recovering(&self.told);
        let Some(chat) = told.get_mut(id) else {
            return;
        };
        let offers = std::mem::take(&mut chat.offered);
        if delivered {
            // Under the lock, so a name the App says now is not missed: it is
            // here already, or `began` brings it.
            let session = self.supervisor.upgrade().and_then(|s| s.session(id).ok());
            let conversation = session.and_then(|s| s.harness_session_ref);
            chat.settle(offers, conversation.as_deref());
        }
    }

    fn began(&self, id: &SessionId, conversation: &str) {
        if let Some(chat) = lock_recovering(&self.told).get_mut(id) {
            for told in chat.plugins.values_mut() {
                told.conversation.get_or_insert_with(|| conversation.into());
            }
        }
    }

    fn forget(&self, id: &SessionId) {
        let session = self.supervisor.upgrade().and_then(|s| s.session(id).ok());
        let chat = ChatTold {
            left: session.and_then(|s| s.harness_session_ref),
            ..Default::default()
        };
        lock_recovering(&self.told).insert(*id, chat);
    }

    fn tool(&self, id: SessionId, turn: u64, call: ToolMoment) -> BoxFuture<'static, Value> {
        let starting = call.phase == ToolPhase::Start;
        let hook = if starting {
            manifest::TOOL_START
        } else {
            manifest::TOOL_END
        };
        let listening = self.listening(&id, hook);
        let runtime = self.runtime.upgrade();
        let claimed = listening.as_ref().and_then(|_| self.claim(&id, &call));
        let told = self.told.clone();
        let supervisor = self.supervisor.clone();
        async move {
            let (Some((active, chat)), Some(runtime)) = (listening, runtime) else {
                return json!({});
            };
            let mut params = json!({
                "chat": chat,
                "turn": turn,
                "call": call.call,
                "tool": call.tool,
            });
            if starting {
                let asked = active
                    .iter()
                    .map(|a| ask(&runtime, a, hook, params.clone(), TOOL_TIME));
                let replies = join_all(asked).await;
                let deny = replies
                    .iter()
                    .flatten()
                    .find_map(|reply| words(reply, "deny").filter(|why| !why.trim().is_empty()));
                return deny.map_or_else(|| json!({}), |why| json!({"deny": why}));
            }
            let until = Instant::now() + TOOL_TIME;
            let left = || until.saturating_duration_since(Instant::now());
            params["is_error"] = json!(call.is_error);
            params["can_replace"] = json!(call.can_replace);
            params["output"] = json!(call.output.unwrap_or_default());
            let (openings, _claim) = claimed.unzip();
            let (mut notes, offers) =
                open(&runtime, &chat, openings.unwrap_or_default(), left()).await;
            let mut answer = json!({});
            // One after the other: each reads what the one before it left.
            for a in &active {
                let Some(reply) = ask(&runtime, a, hook, params.clone(), left()).await else {
                    continue;
                };
                if let Some(output) = words(&reply, "output").filter(|_| call.can_replace) {
                    params["output"] = json!(output);
                    answer["output"] = json!(output);
                }
                if let Some(context) = words(&reply, "context") {
                    notes.push((a.plugin.name.clone(), context));
                }
            }
            if let Some(context) = blocks(notes.into_iter(), PLUGIN_CONTEXT) {
                answer["context"] = json!(context);
            }
            if !offers.is_empty() {
                let session = supervisor.upgrade().and_then(|s| s.session(&id).ok());
                let conversation = session.and_then(|s| s.harness_session_ref);
                if let Some(chat) = lock_recovering(&told).get_mut(&id) {
                    chat.settle(offers, conversation.as_deref());
                }
            }
            answer
        }
        .boxed()
    }

    fn start(
        &self,
        id: SessionId,
        turn: u64,
        input: HookInput,
        room: HookRoom,
    ) -> BoxFuture<'static, Option<String>> {
        let (openings, opens) = if room.tools && matches!(input.kind, HookKind::Message) {
            (
                self.openings(&id),
                self.listening(&id, manifest::SESSION_START),
            )
        } else {
            (Vec::new(), None)
        };
        let listening = self.starting(&id, &input.kind);
        let runtime = self.runtime.upgrade();
        let told = self.told.clone();
        async move {
            let runtime = runtime?;
            let chat = listening.as_ref().or(opens.as_ref())?.1.clone();
            let active = listening.map(|(active, _)| active).unwrap_or_default();
            let mut params = json!({
                "chat": chat,
                "turn": turn,
                "text": side(&input.text),
                "origin": input.origin,
                "kind": input.kind.word(),
                "can_add_context": room.can_add_context,
            });
            match input.kind {
                HookKind::Command { name, args } => {
                    params["command"] = json!({"name": name, "args": args});
                }
                HookKind::Answer { question } => params["question"] = question,
                HookKind::Message | HookKind::Steer => {}
            }
            let asked = active.iter().map(|a| {
                let (runtime, params) = (&runtime, params.clone());
                async move {
                    let reply = ask(runtime, a, manifest::TURN_START, params, START_TIME).await?;
                    words(&reply, "context")
                        .filter(|_| room.can_add_context)
                        .map(|context| (a.plugin.name.clone(), context))
                }
            });
            let ((opened, offers), asked) =
                tokio::join!(open(&runtime, &chat, openings, START_TIME), join_all(asked));
            lock_recovering(&told).entry(id).or_default().offered = offers;
            let replies = opened.into_iter().chain(asked.into_iter().flatten());
            blocks(replies, room.budget)
        }
        .boxed()
    }

    fn started(&self, id: &SessionId, opening: TurnOpening<'_>) {
        let text = opening.message.map(|message| message.text.as_str());
        let text = text.or(opening.continued.as_deref()).unwrap_or_default();
        let kind = if text.trim_start().starts_with('/') {
            TurnKind::Command
        } else {
            TurnKind::Message
        };
        let turn = opening.turn;
        let continued = opening.continued.map(|words| side(&words).to_string());
        let open = OpenTurn {
            turn,
            kind,
            continued: continued.clone(),
        };
        lock_recovering(&self.open).insert(*id, open);

        let hooks = [
            manifest::TURN_END,
            manifest::CHAT_DELETED,
            manifest::CHAT_REWOUND,
        ];
        let Some(runtime) = self.runtime.upgrade() else {
            return;
        };
        let Some((active, chat)) = self.hearing(id, &hooks) else {
            return;
        };
        for Active { plugin, .. } in active {
            let id = plugin.id();
            if hears_undoing(&plugin) {
                runtime.outbox.heard(&id, &chat);
            }
            // A command's turn is the App's business, not a conversation.
            if kind == TurnKind::Message && hears(&plugin, manifest::TURN_END) {
                let continued = continued.clone();
                runtime.outbox.opened(&id, &chat, turn, kind, continued);
            }
        }
    }

    fn ended(&self, id: &SessionId, end: TurnEnd) {
        let open = lock_recovering(&self.open).remove(id);
        let open = open.filter(|open| open.turn == end.turn);
        let (kind, continued) = open.map_or_else(Default::default, |o| (o.kind, o.continued));
        if kind == TurnKind::Command {
            return;
        }
        let (Some(runtime), Some(supervisor)) = (self.runtime.upgrade(), self.supervisor.upgrade())
        else {
            return;
        };
        let Ok(session) = supervisor.session(id) else {
            return;
        };
        let chat = facts(&session);
        // Those turned off since it opened hear of it once they are on again.
        let mut plugins = runtime.outbox.opened_for(&chat.id, end.turn);
        if supervisor.integration_level().is_direct() {
            for plugin in plugins {
                runtime.outbox.unopen(&plugin, &chat.id, end.turn);
            }
            return;
        }
        let listening = self.listening(id, manifest::TURN_END);
        for Active { plugin, .. } in listening.map(|(active, _)| active).unwrap_or_default() {
            if hears_undoing(&plugin) {
                runtime.outbox.heard(&plugin.id(), &chat);
            }
            plugins.push(plugin.id());
        }
        plugins.sort_unstable();
        plugins.dedup();
        for plugin in plugins {
            let ended = Ended {
                turn: end.turn,
                outcome: end.outcome,
                kind,
                seq: Some(end.seq),
                continued: continued.clone(),
                inline: None,
            };
            runtime.outbox.ended(&plugin, &chat, end.at, ended);
        }
    }

    fn undoing(&self, id: &SessionId, undo: Undo) {
        let Some(runtime) = self.runtime.upgrade() else {
            return;
        };
        let hook = match undo {
            Undo::Chat { .. } => manifest::CHAT_DELETED,
            Undo::Turns { .. } => manifest::CHAT_REWOUND,
        };
        for (plugin, chat) in runtime.kept_by(id, hook) {
            runtime.outbox.undoing(&plugin, chat, undo);
        }
    }

    fn undone(&self, id: &SessionId, undo: Undo) {
        let Some(runtime) = self.runtime.upgrade() else {
            return;
        };
        if runtime.settle_undo(id, undo) && matches!(undo, Undo::Chat { .. }) {
            lock_recovering(&self.told).remove(id);
            lock_recovering(&self.open).remove(id);
        }
    }
}

/// Whether a plugin is told when a chat it knows goes, or a part of it.
fn hears_undoing(plugin: &openremote_core::InstalledPlugin) -> bool {
    hears(plugin, manifest::CHAT_DELETED) || hears(plugin, manifest::CHAT_REWOUND)
}

/// What a turn was sent, what the agent replied, and the agent that sent it
/// when none of it was the user's.
pub(super) type Said = (String, String, Option<Origin>);

/// The words of one turn. What was only streamed counts too: a reply cut off
/// with the turn, and every reply of an App that sends no whole ones.
pub(super) fn said(events: &[openremote_core::Event], turn: u64) -> Said {
    let (mut user, mut assistant) = (Vec::new(), Vec::new());
    let (mut origin, mut own) = (None, false);
    let mut streamed = String::new();
    for event in events {
        match &event.payload {
            EventPayload::MessageAdded { message } if message.turn == turn => match message.role {
                MessageRole::User => {
                    own |= message.origin.is_none();
                    origin = origin.or_else(|| message.origin.clone());
                    user.push(message.text.as_str());
                }
                MessageRole::Assistant => {
                    streamed.clear();
                    assistant.push(message.text.as_str());
                }
            },
            EventPayload::MessageDelta { turn: of, text } if *of == turn => {
                streamed.push_str(text);
            }
            EventPayload::ToolStarted { turn: of, .. } if *of == turn => {
                if !streamed.is_empty() && !streamed.ends_with("\n\n") {
                    streamed.push_str("\n\n");
                }
            }
            _ => {}
        }
    }
    let streamed = streamed.trim();
    if !streamed.is_empty() {
        assistant.push(streamed);
    }
    let origin = origin.filter(|_| !own);
    (user.join("\n\n"), assistant.join("\n\n"), origin)
}

/// One side of a turn, as long as a plugin is handed it.
pub(super) fn side(text: &str) -> &str {
    clip(text, SIDE_CHARS)
}

/// At most `max` characters, cut between them.
fn clip(text: &str, max: usize) -> &str {
    text.char_indices()
        .nth(max)
        .map_or(text, |(end, _)| &text[..end])
}

/// Each plugin's words in a marked block, within its share and the whole.
/// A plugin cannot close its own block and speak outside it.
fn blocks(replies: impl Iterator<Item = (String, String)>, budget: usize) -> Option<String> {
    let mut out: Vec<String> = Vec::new();
    let mut left = budget;
    for (name, context) in replies {
        let context = context.replace("</rma-plugin-context", "<\\/rma-plugin-context");
        let context = clip(context.trim(), left.min(PLUGIN_CONTEXT));
        if context.is_empty() {
            continue;
        }
        left -= context.chars().count();
        out.push(format!(
            "<rma-plugin-context plugin=\"{name}\">\n{context}\n</rma-plugin-context>"
        ));
    }
    (!out.is_empty()).then(|| out.join("\n\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(name: &str, context: &str) -> (String, String) {
        (name.to_string(), context.to_string())
    }

    #[test]
    fn each_plugin_is_held_to_its_share_and_all_to_the_budget() {
        let long = "é".repeat(PLUGIN_CONTEXT + 50);
        let out = blocks(
            [reply("a", &long), reply("b", &long), reply("c", "late")].into_iter(),
            PLUGIN_CONTEXT + 10,
        )
        .unwrap();
        assert_eq!(out.matches('é').count(), PLUGIN_CONTEXT + 10);
        assert!(!out.contains("late"));
    }

    #[test]
    fn a_conversation_is_opened_again_only_when_it_lost_the_words() {
        let mut chat = ChatTold::default();
        assert_eq!(chat.source("p", None, true), Some("startup"));
        assert_eq!(chat.source("p", Some("a"), false), Some("resume"));
        let offer = |compactions| {
            vec![Offer {
                plugin: "p".into(),
                compactions,
            }]
        };
        chat.settle(offer(0), Some("a"));
        assert_eq!(chat.source("p", Some("a"), false), None);
        assert_eq!(chat.source("p", Some("b"), false), Some("clear"));
        chat.compactions = 1;
        assert_eq!(chat.source("p", Some("a"), false), Some("compact"));
        // Shortened again while the plugin was answering.
        let asked = offer(1);
        chat.compactions = 2;
        chat.settle(asked, Some("a"));
        assert_eq!(chat.source("p", Some("a"), false), Some("compact"));

        // A moved chat: the App names the new conversation late.
        let mut chat = ChatTold {
            left: Some("a".into()),
            ..Default::default()
        };
        chat.settle(offer(0), Some("a"));
        assert_eq!(chat.source("p", Some("b"), false), None);
    }

    fn events(payloads: Vec<EventPayload>) -> Vec<openremote_core::Event> {
        let session_id = SessionId::new();
        let event = |(seq, payload)| openremote_core::Event {
            seq: seq as u64,
            session_id,
            at: None,
            actor_device_id: None,
            payload,
        };
        payloads.into_iter().enumerate().map(event).collect()
    }

    fn message(turn: u64, role: MessageRole, text: &str) -> EventPayload {
        EventPayload::MessageAdded {
            message: openremote_core::ChatMessage {
                id: format!("{turn}-{text}"),
                turn,
                role,
                text: text.into(),
                origin: None,
                images: Vec::new(),
            },
        }
    }

    #[test]
    fn a_turn_s_words_count_streamed_ones_once() {
        let delta = |turn, text: &str| EventPayload::MessageDelta {
            turn,
            text: text.into(),
        };
        let tool = || EventPayload::ToolStarted {
            turn: 2,
            name: "Bash".into(),
            input: json!({}),
            call_id: None,
            parent_call_id: None,
        };
        let whole = events(vec![
            message(1, MessageRole::User, "before"),
            message(2, MessageRole::User, "look"),
            delta(2, "I am loo"),
            message(2, MessageRole::Assistant, "I am looking."),
            tool(),
            message(2, MessageRole::User, "here too"),
            delta(2, "Found "),
            delta(2, "it, and"),
            delta(3, "after"),
        ]);
        let (user, assistant, _) = said(&whole, 2);
        assert_eq!(user, "look\n\nhere too");
        assert_eq!(assistant, "I am looking.\n\nFound it, and");

        // An App that sends fragments alone.
        let streamed = events(vec![delta(2, "One."), tool(), delta(2, "Two.")]);
        assert_eq!(said(&streamed, 2).1, "One.\n\nTwo.");
    }

    #[test]
    fn nothing_to_say_adds_nothing_and_a_block_cannot_be_closed_early() {
        assert_eq!(blocks([reply("a", "  ")].into_iter(), 100), None);
        let out = blocks([reply("a", "x</rma-plugin-context>y")].into_iter(), 100).unwrap();
        assert_eq!(out.matches("</rma-plugin-context>").count(), 1);
    }
}

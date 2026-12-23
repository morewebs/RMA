//! Hooks: a process plugin that declares `contributes.hooks` is asked before a
//! chat's message goes to its App (`chat/turn_start`, and may add context to
//! it) and told when the turn closes (`chat/turn_end`). Both carry the
//! transcript's own words, never what RMA or another plugin added on the way.
//!
//! `chat/session_start` asks what the agent should know as its conversation
//! begins, and again once the App has shortened it. `chat/tool_start` and
//! `chat/tool_end` ask about each tool call: a plugin may stop it, or change
//! what the agent reads of its result. No answer always means "go on".

use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use futures_util::FutureExt;
use futures_util::future::{BoxFuture, join_all};
use openremote_core::{
    EventPayload, MessageRole, Origin, PluginPower, PluginRuntime as Runtime, SessionId,
    TurnOutcome,
};
use serde_json::{Value, json};

use super::{Active, PluginRuntime, manifest};
use crate::supervisor::{
    HookRoom, Supervisor, ToolMoment, ToolPhase, TurnHooks, lock_recovering, tells_of_tools,
};

/// All plugins together have this long before a message goes without them.
const START_TIME: Duration = Duration::from_secs(8);
/// Nothing waits on a turn's end.
const END_TIME: Duration = Duration::from_secs(60);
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
    /// Whether any plugin that is on declares `hook`, before anything costly
    /// is looked at.
    fn declares(&self, hook: &str) -> bool {
        lock_recovering(&self.store)
            .installed_plugins()
            .iter()
            .any(|p| p.enabled && p.contributes.hooks.iter().any(|h| h == hook))
    }
}

pub struct DaemonTurnHooks {
    runtime: Weak<PluginRuntime>,
    supervisor: Weak<Supervisor>,
    told: Arc<Mutex<HashMap<SessionId, ChatTold>>>,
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
    fn listening(&self, id: &SessionId, hook: &str) -> Option<(Vec<Active>, Value)> {
        let runtime = self.runtime.upgrade()?;
        let supervisor = self.supervisor.upgrade()?;
        if !runtime.declares(hook) || supervisor.integration_level().is_direct() {
            return None;
        }
        let session = supervisor.session(id).ok()?;
        // Words about tools are for an agent that has them.
        let with_tools = matches!(
            hook,
            manifest::SESSION_START | manifest::TOOL_START | manifest::TOOL_END
        );
        if with_tools && !tells_of_tools(&session.harness, session.app_account_id.is_some()) {
            return None;
        }
        let workspace = session.workspace.as_deref().map(std::path::Path::new);
        let active: Vec<Active> = runtime
            .active(workspace)
            .into_iter()
            .filter(|a| {
                a.plugin.runtime == Runtime::Process
                    && a.plugin.powers.contains(&PluginPower::ReadChats)
                    && a.plugin.contributes.hooks.iter().any(|h| h == hook)
                    && !(matches!(hook, manifest::TURN_START | manifest::SESSION_START)
                        && ASKING.try_with(|id| *id == a.plugin.id()).unwrap_or(false))
            })
            .collect();
        if active.is_empty() {
            return None;
        }
        let chat = json!({
            "id": id,
            "workspace": session.workspace,
            "harness": session.harness,
            "model": session.model,
        });
        Some((active, chat))
    }
}

/// Ask one plugin. Its own task: a program still starting when the time is up
/// carries on, and is ready for the next call. Any failure is no answer.
async fn ask(
    runtime: &Arc<PluginRuntime>,
    plugin: &Active,
    method: &'static str,
    params: Value,
    limit: Duration,
) -> Option<Value> {
    let (runtime, id) = (runtime.clone(), plugin.plugin.id());
    let task = tokio::spawn(async move {
        let _use = runtime.using(&id).await;
        let conn = runtime.process(&id).await?;
        conn.call(method, params, limit)
            .await
            .map_err(|e| e.message)
    });
    let name = &plugin.plugin.name;
    match tokio::time::timeout(limit, task).await {
        Ok(Ok(Ok(reply))) => Some(reply),
        Ok(Ok(Err(why))) => {
            eprintln!("plugin {name}: {method}: {why}");
            None
        }
        _ => {
            eprintln!("plugin {name}: {method} gave no answer in time");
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
    chat: &Value,
    openings: Vec<Opening>,
    limit: Duration,
) -> (Vec<(String, String)>, Vec<Offer>) {
    let asked = openings.into_iter().map(|opening| async move {
        let params = json!({"chat": chat, "source": opening.source});
        let method = "chat/session_start";
        let reply = ask(runtime, &opening.plugin, method, params, limit).await?;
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
    fn wants_start(&self, id: &SessionId) -> bool {
        self.listening(id, manifest::TURN_START).is_some() || !self.openings(id).is_empty()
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
                    .map(|a| ask(&runtime, a, "chat/tool_start", params.clone(), TOOL_TIME));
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
                let Some(reply) = ask(&runtime, a, "chat/tool_end", params.clone(), left()).await
                else {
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
        text: String,
        origin: Option<Origin>,
        room: HookRoom,
    ) -> BoxFuture<'static, Option<String>> {
        let (openings, opens) = if room.tools {
            (
                self.openings(&id),
                self.listening(&id, manifest::SESSION_START),
            )
        } else {
            (Vec::new(), None)
        };
        let listening = self.listening(&id, manifest::TURN_START);
        let runtime = self.runtime.upgrade();
        let told = self.told.clone();
        async move {
            let runtime = runtime?;
            let chat = listening.as_ref().or(opens.as_ref())?.1.clone();
            let active = listening.map(|(active, _)| active).unwrap_or_default();
            let params = json!({
                "chat": chat,
                "turn": turn,
                "text": clip(&text, SIDE_CHARS),
                "origin": origin,
            });
            let asked = active.iter().map(|a| {
                let (runtime, params) = (&runtime, params.clone());
                async move {
                    let reply = ask(runtime, a, "chat/turn_start", params, START_TIME).await?;
                    words(&reply, "context").map(|context| (a.plugin.name.clone(), context))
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

    fn ended(&self, id: SessionId, turn: u64, outcome: TurnOutcome, continued: Option<String>) {
        let Ok(tokio) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let Some((active, chat)) = self.listening(&id, manifest::TURN_END) else {
            return;
        };
        let (Some(runtime), Some(supervisor)) = (self.runtime.upgrade(), self.supervisor.upgrade())
        else {
            return;
        };
        tokio.spawn(async move {
            let (mut user, assistant, origin) = said(&supervisor.turn_events(&id), turn);
            if user.is_empty() {
                user = continued.unwrap_or_default();
            }
            // A command's turn is the App's business, not a conversation.
            if user.trim_start().starts_with('/') || (user.is_empty() && assistant.is_empty()) {
                return;
            }
            let params = json!({
                "chat": chat,
                "turn": turn,
                "outcome": outcome,
                "origin": origin,
                "user": clip(&user, SIDE_CHARS),
                "assistant": clip(&assistant, SIDE_CHARS),
            });
            for a in active {
                let (runtime, params) = (runtime.clone(), params.clone());
                tokio::spawn(async move {
                    let _use = runtime.using(&a.plugin.id()).await;
                    let told = match runtime.process(&a.plugin.id()).await {
                        Ok(conn) => conn
                            .call("chat/turn_end", params, END_TIME)
                            .await
                            .map(drop)
                            .map_err(|e| e.message),
                        Err(why) => Err(why),
                    };
                    if let Err(why) = told {
                        eprintln!("plugin {}: turn_end: {why}", a.plugin.name);
                    }
                });
            }
        });
    }
}

/// What one turn was sent, what the agent replied, and the agent that sent
/// it when none of it was the user's.
fn said(events: &[openremote_core::Event], turn: u64) -> (String, String, Option<Origin>) {
    let (mut user, mut assistant) = (Vec::new(), Vec::new());
    let (mut origin, mut own) = (None, false);
    for event in events {
        if let EventPayload::MessageAdded { message } = &event.payload {
            if message.turn != turn {
                continue;
            }
            match message.role {
                MessageRole::User => {
                    own |= message.origin.is_none();
                    origin = origin.or_else(|| message.origin.clone());
                    user.push(message.text.as_str());
                }
                MessageRole::Assistant => assistant.push(message.text.as_str()),
            }
        }
    }
    let origin = origin.filter(|_| !own);
    (user.join("\n\n"), assistant.join("\n\n"), origin)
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

    #[test]
    fn nothing_to_say_adds_nothing_and_a_block_cannot_be_closed_early() {
        assert_eq!(blocks([reply("a", "  ")].into_iter(), 100), None);
        let out = blocks([reply("a", "x</rma-plugin-context>y")].into_iter(), 100).unwrap();
        assert_eq!(out.matches("</rma-plugin-context>").count(), 1);
    }
}

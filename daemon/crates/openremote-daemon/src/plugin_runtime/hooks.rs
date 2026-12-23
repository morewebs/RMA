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
use crate::supervisor::{Supervisor, ToolMoment, ToolPhase, TurnHooks, lock_recovering};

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
    told: ToldMap,
}

/// Which conversations each plugin has been asked to open.
type ToldMap = Arc<Mutex<HashMap<(SessionId, String), Told>>>;

/// The conversation a plugin's opening words went into.
struct Told {
    /// The App's own name for it; None until the App said one.
    conversation: Option<String>,
    compacted: bool,
}

/// A plugin that is to open a chat's conversation, and why.
struct Opening {
    plugin: Active,
    source: &'static str,
    conversation: Option<String>,
}

impl DaemonTurnHooks {
    pub fn new(runtime: Weak<PluginRuntime>, supervisor: Weak<Supervisor>) -> Self {
        Self {
            runtime,
            supervisor,
            told: ToldMap::default(),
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
        let conversation = session.harness_session_ref;
        let mut told = lock_recovering(&self.told);
        active
            .into_iter()
            .filter_map(|plugin| {
                let source = match told.get_mut(&(*id, plugin.plugin.id())) {
                    None if session.next_turn <= 1 => "startup",
                    None => "resume",
                    Some(t) if t.compacted => "compact",
                    Some(t) => {
                        if t.conversation.is_none() {
                            t.conversation.clone_from(&conversation);
                        }
                        if conversation.is_none() || t.conversation == conversation {
                            return None;
                        }
                        "clear"
                    }
                };
                Some(Opening {
                    plugin,
                    source,
                    conversation: conversation.clone(),
                })
            })
            .collect()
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
        let workspace = session.workspace.as_deref().map(std::path::Path::new);
        let active: Vec<Active> = runtime
            .active(workspace)
            .into_iter()
            .filter(|a| {
                a.plugin.runtime == Runtime::Process
                    && a.plugin.powers.contains(&PluginPower::ReadChats)
                    && a.plugin.contributes.hooks.iter().any(|h| h == hook)
                    && !(hook == manifest::TURN_START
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

/// Ask the plugins to open the conversation; each is asked once for it.
async fn open(
    runtime: &Arc<PluginRuntime>,
    told: &ToldMap,
    id: SessionId,
    chat: &Value,
    openings: Vec<Opening>,
    limit: Duration,
) -> Vec<(String, String)> {
    let asked = openings.into_iter().map(|opening| async move {
        let params = json!({"chat": chat, "source": opening.source});
        let method = "chat/session_start";
        let reply = ask(runtime, &opening.plugin, method, params, limit).await?;
        lock_recovering(told).insert(
            (id, opening.plugin.plugin.id()),
            Told {
                conversation: opening.conversation,
                compacted: false,
            },
        );
        words(&reply, "context").map(|context| (opening.plugin.plugin.name.clone(), context))
    });
    join_all(asked).await.into_iter().flatten().collect()
}

impl TurnHooks for DaemonTurnHooks {
    fn wants_start(&self, id: &SessionId) -> bool {
        self.listening(id, manifest::TURN_START).is_some() || !self.openings(id).is_empty()
    }

    fn wants_tools(&self, id: &SessionId) -> bool {
        self.listening(id, manifest::TOOL_START).is_some()
            || self.listening(id, manifest::TOOL_END).is_some()
    }

    fn compacted(&self, id: &SessionId) {
        for ((chat, _), told) in lock_recovering(&self.told).iter_mut() {
            if chat == id {
                told.compacted = true;
            }
        }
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
        // A conversation shortened in the middle of a turn has no message
        // coming to carry the opening words: this result does.
        let openings: Vec<Opening> = if starting {
            Vec::new()
        } else {
            let mut due = self.openings(&id);
            due.retain(|o| o.source == "compact");
            due
        };
        let told = self.told.clone();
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
            params["output"] = json!(call.output);
            let mut notes = open(&runtime, &told, id, &chat, openings, left()).await;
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
        budget: usize,
    ) -> BoxFuture<'static, Option<String>> {
        let openings = self.openings(&id);
        let opens = self.listening(&id, manifest::SESSION_START);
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
            let (opened, asked) = tokio::join!(
                open(&runtime, &told, id, &chat, openings, START_TIME),
                join_all(asked)
            );
            let replies = opened.into_iter().chain(asked.into_iter().flatten());
            blocks(replies, budget)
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
    fn nothing_to_say_adds_nothing_and_a_block_cannot_be_closed_early() {
        assert_eq!(blocks([reply("a", "  ")].into_iter(), 100), None);
        let out = blocks([reply("a", "x</rma-plugin-context>y")].into_iter(), 100).unwrap();
        assert_eq!(out.matches("</rma-plugin-context>").count(), 1);
    }
}

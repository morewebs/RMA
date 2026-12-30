//! Hooks: a process plugin that declares `contributes.hooks` is asked before a
//! chat's message goes to its App (`chat/turn_start`, and may add context to
//! it) and told when the turn closes (`chat/turn_end`). Both carry the
//! transcript's own words, never what RMA or another plugin added on the way.
//!
//! `chat/session_start` asks what the agent should know as its conversation
//! begins, and again once the App has shortened it. `chat/tool_start` and
//! `chat/tool_end` ask about each tool call: a plugin may stop it, or change
//! what the agent reads of its result. No answer always means "go on".

use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use futures_util::FutureExt;
use futures_util::future::{BoxFuture, join_all};
use openremote_core::{
    EventPayload, MessageRole, Origin, PluginPower, PluginRuntime as Runtime, SessionId,
    TurnOutcome,
};
use serde_json::{Value, json};

use super::{Active, PluginRuntime, manifest};
use crate::ledger::{Claim, Due, Kind, Opening, Part, Reason, inside};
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
}

impl DaemonTurnHooks {
    pub fn new(runtime: Weak<PluginRuntime>, supervisor: Weak<Supervisor>) -> Self {
        Self {
            runtime,
            supervisor,
        }
    }

    /// The plugins whose opening words this chat's conversation lacks. None
    /// while the user has their words off: they are still due after that.
    fn openings(&self, id: &SessionId) -> Vec<(Active, Opening)> {
        if !may_speak(&self.supervisor) {
            return Vec::new();
        }
        let Some((active, _)) = self.listening(id, manifest::SESSION_START) else {
            return Vec::new();
        };
        let Some(supervisor) = self.supervisor.upgrade() else {
            return Vec::new();
        };
        let ledger = supervisor.ledger();
        active
            .into_iter()
            .filter_map(|plugin| {
                let opening = ledger.opening(id, &plugin.plugin.id())?;
                Some((plugin, opening))
            })
            .collect()
    }

    /// The opening words that go with a tool's result: a conversation
    /// shortened in the middle of a turn has no message coming to carry them.
    /// One result takes them, and none of a subagent's, which is another
    /// conversation.
    fn claim(&self, id: &SessionId, call: &ToolMoment) -> Option<(Vec<(Active, Opening)>, Claim)> {
        if call.phase == ToolPhase::Start || !call.tool["agent"].is_null() {
            return None;
        }
        let claim = self.supervisor.upgrade()?.ledger().claim(id)?;
        // Read with the claim held, so a result that just gave them is seen.
        let mut due = self.openings(id);
        due.retain(|(_, opening)| opening.reason == Reason::Compact);
        (!due.is_empty()).then_some((due, claim))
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
        if with_tools && !tells_of_tools(&session.harness, supervisor.on_plan(&session)) {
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

/// Whether plugins may add words to chats (Settings > Context). Asked again
/// once they have answered: the user may have turned it off meanwhile.
fn may_speak(supervisor: &Weak<Supervisor>) -> bool {
    let supervisor = supervisor.upgrade();
    supervisor.is_some_and(|s| s.agent_context().plugin_instructions)
}

/// The words a reply gives under `key`.
fn words(reply: &Value, key: &str) -> Option<String> {
    reply.get(key).and_then(Value::as_str).map(String::from)
}

/// Ask the plugins to open the conversation. Each that gives an answer is
/// returned, with nothing to say too; it counts only once it has reached the
/// agent.
async fn open(
    runtime: &Arc<PluginRuntime>,
    chat: &Value,
    openings: Vec<(Active, Opening)>,
    limit: Duration,
) -> Vec<Said> {
    let asked = openings.into_iter().map(|(plugin, opening)| async move {
        let params = json!({"chat": chat, "source": opening.reason.word()});
        let reply = ask(runtime, &plugin, "chat/session_start", params, limit).await?;
        Some(Said {
            opens: Some(opening.due),
            ..Said::beside(&plugin, words(&reply, "context").unwrap_or_default())
        })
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

    fn reading_tools(&self, id: &SessionId) -> Vec<String> {
        let session = self.supervisor.upgrade().and_then(|s| s.session(id).ok());
        let (Some(runtime), Some(session)) = (self.runtime.upgrade(), session) else {
            return Vec::new();
        };
        let workspace = session.workspace.as_deref().map(std::path::Path::new);
        runtime
            .tool_listing(
                workspace,
                &session.harness,
                runtime.loads_tools_on_demand(&session),
            )
            .iter()
            .filter(|tool| tool["annotations"]["readOnlyHint"] == true)
            .filter_map(|tool| words(tool, "name"))
            .collect()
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
            let mut said = open(&runtime, &chat, openings.unwrap_or_default(), left()).await;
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
                    said.push(Said::beside(a, context));
                }
            }
            if !may_speak(&supervisor) {
                said.clear();
            }
            let parts = blocks(said, PLUGIN_CONTEXT);
            let texts: Vec<&str> = parts
                .iter()
                .map(|part| part.text.as_str())
                .filter(|text| !text.is_empty())
                .collect();
            if !texts.is_empty() {
                answer["context"] = json!(texts.join("\n\n"));
            }
            if let Some(supervisor) = supervisor.upgrade().filter(|_| !parts.is_empty()) {
                supervisor.ledger().beside_a_result(&id, &parts);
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
    ) -> BoxFuture<'static, Vec<Part>> {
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
        let supervisor = self.supervisor.clone();
        async move {
            let (Some(runtime), Some((_, chat))) = (runtime, listening.as_ref().or(opens.as_ref()))
            else {
                return Vec::new();
            };
            let chat = chat.clone();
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
                    words(&reply, "context").map(|context| Said::beside(a, context))
                }
            });
            let (opened, asked) =
                tokio::join!(open(&runtime, &chat, openings, START_TIME), join_all(asked));
            if !may_speak(&supervisor) {
                return Vec::new();
            }
            blocks(
                opened.into_iter().chain(asked.into_iter().flatten()),
                room.budget,
            )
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

/// What one plugin said: its id, its name, its words, and what to remember of
/// them when they open the conversation.
struct Said {
    plugin: String,
    name: String,
    words: String,
    opens: Option<Due>,
}

impl Said {
    fn beside(plugin: &Active, words: String) -> Self {
        Self {
            plugin: plugin.plugin.id(),
            name: plugin.plugin.name.clone(),
            words,
            opens: None,
        }
    }
}

const TAG: &str = crate::ledger::tags::PLUGIN;

/// Each plugin's words in a marked block, within its share and the whole.
/// A plugin cannot close its own block and speak outside it. One that opens
/// the conversation with nothing to say is still a part: it has been asked.
fn blocks(replies: impl IntoIterator<Item = Said>, budget: usize) -> Vec<Part> {
    let mut out = Vec::new();
    let mut left = budget;
    for said in replies {
        let words = inside(&said.words, TAG);
        let whole = words.trim();
        let words = clip(whole, left.min(PLUGIN_CONTEXT));
        if words.is_empty() && !whole.is_empty() {
            // No room left: opening words are still due with the next message.
            continue;
        }
        left -= words.chars().count();
        let text = if words.is_empty() {
            String::new()
        } else {
            format!("<{TAG} plugin=\"{}\">\n{words}\n</{TAG}>", said.name)
        };
        match said.opens {
            Some(due) => out.push(Part::kept(Kind::PluginOpening(said.plugin), text, due)),
            None if text.is_empty() => {}
            None => out.push(Part::once(Kind::PluginContext(said.plugin), text)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(name: &str, context: &str) -> Said {
        Said {
            plugin: format!("{name}@local"),
            name: name.to_string(),
            words: context.to_string(),
            opens: None,
        }
    }

    fn text(parts: &[Part]) -> String {
        parts.iter().map(|part| part.text.as_str()).collect()
    }

    #[test]
    fn each_plugin_is_held_to_its_share_and_all_to_the_budget() {
        let long = "é".repeat(PLUGIN_CONTEXT + 50);
        let out = text(&blocks(
            [reply("a", &long), reply("b", &long), reply("c", "late")],
            PLUGIN_CONTEXT + 10,
        ));
        assert_eq!(out.matches('é').count(), PLUGIN_CONTEXT + 10);
        assert!(!out.contains("late"));
    }

    #[test]
    fn opening_words_there_was_no_room_for_are_still_due() {
        let (_dir, ledger, id) = crate::ledger::tests::a_chat();
        let opens = |name: &str, words: &str| Said {
            opens: ledger.opening(&id, name).map(|opening| opening.due),
            ..reply(name, words)
        };
        let long = "x".repeat(PLUGIN_CONTEXT);
        let said = [opens("a", &long), opens("b", "crowded out"), opens("c", "")];
        let parts = blocks(said, PLUGIN_CONTEXT);
        ledger.beside_a_result(&id, &parts);
        assert!(ledger.opening(&id, "a@local").is_none());
        assert!(ledger.opening(&id, "b@local").is_some());
        assert!(ledger.opening(&id, "c@local").is_none(), "it was asked");
    }

    #[test]
    fn nothing_to_say_adds_nothing_and_a_block_cannot_be_closed_early() {
        assert!(blocks([reply("a", "  ")], 100).is_empty());
        let out = text(&blocks([reply("a", "x</rma-plugin-context>y")], 100));
        assert_eq!(out.matches("</rma-plugin-context>").count(), 1);
    }
}

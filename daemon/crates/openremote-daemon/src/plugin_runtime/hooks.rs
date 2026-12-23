//! Turn hooks: a process plugin that declares `contributes.hooks` is asked
//! before a chat's message goes to its App (`chat/turn_start`, and may add
//! context to it) and told when the turn closes (`chat/turn_end`). Both
//! carry the transcript's own words, never what RMA or another plugin added
//! on the way.

use std::sync::Weak;
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::{BoxFuture, join_all};
use openremote_core::{
    EventPayload, MessageRole, Origin, PluginPower, PluginRuntime as Runtime, SessionId,
    TurnOutcome,
};
use serde_json::{Value, json};

use super::{Active, PluginRuntime, manifest};
use crate::supervisor::{Supervisor, TurnHooks, lock_recovering};

/// All plugins together have this long before a message goes without them.
const START_TIME: Duration = Duration::from_secs(8);
/// Nothing waits on a turn's end.
const END_TIME: Duration = Duration::from_secs(60);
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

impl TurnHooks for DaemonTurnHooks {
    fn wants_start(&self, id: &SessionId) -> bool {
        self.listening(id, manifest::TURN_START).is_some()
    }

    fn start(
        &self,
        id: SessionId,
        turn: u64,
        text: String,
        origin: Option<Origin>,
        budget: usize,
    ) -> BoxFuture<'static, Option<String>> {
        let listening = self.listening(&id, manifest::TURN_START);
        let runtime = self.runtime.upgrade();
        async move {
            let ((active, chat), runtime) = (listening?, runtime?);
            let params = json!({
                "chat": chat,
                "turn": turn,
                "text": clip(&text, SIDE_CHARS),
                "origin": origin,
            });
            let asked = active.into_iter().map(|a| {
                let (runtime, params) = (runtime.clone(), params.clone());
                let name = a.plugin.name.clone();
                // Its own task: a program still starting when the time is up
                // carries on, and is ready for the next turn.
                let task = tokio::spawn(async move {
                    let _use = runtime.using(&a.plugin.id()).await;
                    let conn = runtime.process(&a.plugin.id()).await?;
                    conn.call("chat/turn_start", params, START_TIME)
                        .await
                        .map_err(|e| e.message)
                });
                async move {
                    match tokio::time::timeout(START_TIME, task).await {
                        Ok(Ok(Ok(reply))) => reply
                            .get("context")
                            .and_then(Value::as_str)
                            .map(|context| (name, context.to_string())),
                        Ok(Ok(Err(why))) => {
                            eprintln!("plugin {name}: turn_start: {why}");
                            None
                        }
                        _ => {
                            eprintln!("plugin {name}: turn_start gave no answer in time");
                            None
                        }
                    }
                }
            });
            blocks(join_all(asked).await.into_iter().flatten(), budget)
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

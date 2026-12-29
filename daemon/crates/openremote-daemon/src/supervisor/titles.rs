//! What a chat is called. It starts as the first line of its first message and
//! takes the title its App writes for it, unless someone chose a name.

use std::collections::HashMap;
use std::sync::{Arc, Mutex as StdMutex, Weak};
use std::time::Duration;

use openremote_core::{ChatMessage, EventPayload, MessageRole, Session, SessionId, TitleSource};

use super::{Supervisor, SupervisorError, lock_recovering};
use crate::native_chats::NativeChats;

/// How long an App may take over a title.
const ANSWER_WAIT: Duration = Duration::from_secs(60);
/// A first message of fewer words, such as "let's continue", says too little:
/// the title is written again once there is a reply.
const ENOUGH_WORDS: usize = 6;
/// How much of a chat its title is written from: the first message, and as
/// many of the last ones as fit.
const ABOUT: usize = 6_000;
const ONE_MESSAGE: usize = 1_200;

/// How often each chat's App was asked for a title unbidden, since RMA
/// started: at a message, and once more after a reply.
#[derive(Default)]
pub(super) struct Titles {
    asked: StdMutex<HashMap<SessionId, Asked>>,
}

#[derive(Default)]
struct Asked {
    times: u8,
    /// Its answer is still to come.
    waiting: bool,
    /// The App has replied in the chat while its title was still to come.
    replied: bool,
}

/// What a chat is about, short enough to ask with. Tool calls are left out.
fn about(messages: &[ChatMessage]) -> String {
    let said: Vec<String> = messages
        .iter()
        .filter(|message| !message.text.trim().is_empty())
        .map(|message| {
            let who = match message.role {
                MessageRole::User => "User",
                MessageRole::Assistant => "Assistant",
            };
            let text: String = message.text.trim().chars().take(ONE_MESSAGE).collect();
            format!("{who}: {text}")
        })
        .collect();
    let Some((first, rest)) = said.split_first() else {
        return String::new();
    };
    let mut room = ABOUT.saturating_sub(first.chars().count());
    let last: Vec<&String> = rest
        .iter()
        .rev()
        .take_while(|line| {
            let size = line.chars().count();
            let fits = size <= room;
            room = room.saturating_sub(size);
            fits
        })
        .collect();
    let mut lines = vec![first.as_str()];
    if last.len() < rest.len() {
        lines.push("[...]");
    }
    lines.extend(last.into_iter().rev().map(String::as_str));
    lines.join("\n\n")
}

/// A model's answer as a title. One that goes on is no title.
fn written(answer: &str) -> Option<String> {
    let line = answer.lines().map(str::trim).find(|l| !l.is_empty())?;
    (line.chars().count() <= LONGEST).then(|| plain(line))?
}

/// A title is a line in a list. An App that sends more sent something else.
const LONGEST: usize = 120;

/// An App's title as one plain line: without the quotes or the full stop a
/// model puts around one, or nothing where no words are left.
fn plain(title: &str) -> Option<String> {
    let line = title.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut title = line.as_str();
    for (open, close) in [('"', '"'), ('“', '”'), ('\'', '\''), ('`', '`'), ('*', '*')] {
        while let Some(inner) = title
            .strip_prefix(open)
            .and_then(|rest| rest.strip_suffix(close))
            .filter(|inner| !inner.contains([open, close]) || inner.starts_with(open))
        {
            title = inner.trim();
        }
    }
    if !title.ends_with("..") {
        title = title.strip_suffix('.').unwrap_or(title);
    }
    let title: String = title.chars().take(LONGEST).collect();
    let title = title.trim();
    (!title.is_empty()).then(|| title.to_string())
}

impl Supervisor {
    /// Name a chat as its App does, where the name it has is not above
    /// `over`. The chat keeps its place in the list: nothing was said in it.
    fn name_from_app(&self, id: &SessionId, title: &str, over: TitleSource) -> Option<Session> {
        let title = plain(title)?;
        let (session, events) = self.with_store(|store| {
            let mut session = store.session(id).ok()?.clone();
            let source = store.title_source(id);
            let known = session.title.as_deref() == Some(title.as_str());
            if source > Some(over) || !store.executes_here(&session) {
                return None;
            }
            if known && source == Some(TitleSource::App) {
                return Some((session, Vec::new()));
            }
            session.title = Some(title);
            session.title_source = Some(TitleSource::App);
            let update = EventPayload::SessionUpdated {
                session: session.clone(),
            };
            let events = store.append_batch(*id, vec![update]).ok()?;
            Some((session, events))
        })?;
        self.publish_batch(id, &events);
        Some(session)
    }

    /// A running chat's App named it.
    pub(super) fn title_reported(&self, id: &SessionId, title: &str) {
        self.name_from_app(id, title, TitleSource::App);
    }

    fn messages(&self, id: &SessionId) -> Vec<ChatMessage> {
        let events = self.turn_events(id).into_iter();
        events
            .filter_map(|event| match event.payload {
                EventPayload::MessageAdded { message } => Some(message),
                _ => None,
            })
            .collect()
    }

    fn writes_titles(&self, harness: &str) -> bool {
        let registry = self.registry.read().expect("registry lock");
        let harnesses = registry.harnesses();
        harnesses.iter().any(|h| h.id == harness && h.honors.titles)
    }

    /// A message has reached the App of a chat that is still called by its
    /// first one: have it named. Nobody looks for a worker's chat, a bot's or
    /// a rule's by its title, so those ask for none.
    pub(super) fn wants_title(&self, id: &SessionId) {
        let unnamed = self.with_store(|s| s.title_source(id)) == Some(TitleSource::FirstMessage);
        if unnamed && !lock_recovering(&self.titles.asked).contains_key(id) {
            self.ask_unbidden(id, false);
        }
    }

    /// The App has replied. Where its first title came to nothing, or was
    /// written from next to no words, it can do better now.
    pub(super) fn wants_better_title(&self, id: &SessionId) {
        match lock_recovering(&self.titles.asked).get_mut(id) {
            // Whether it needs a better one shows when this one is here.
            Some(asked) if asked.times == 1 && asked.waiting => {
                asked.replied = true;
                return;
            }
            Some(asked) if asked.times == 1 => {}
            _ => return,
        }
        let few_words = || {
            let mut said = self.messages(id).into_iter();
            said.find(|m| m.role == MessageRole::User && !m.text.trim().is_empty())
                .is_some_and(|first| first.text.split_whitespace().count() < ENOUGH_WORDS)
        };
        let better = match self.with_store(|s| s.title_source(id)) {
            Some(TitleSource::FirstMessage) => true,
            Some(TitleSource::App) => few_words(),
            _ => false,
        };
        if better {
            self.ask_unbidden(id, true);
        }
    }

    /// Have the App name the chat, in the background. Where that fails the
    /// chat keeps the name it has, and nobody is told.
    fn ask_unbidden(&self, id: &SessionId, again: bool) {
        let Ok(session) = self.session(id) else {
            return;
        };
        if session.parent.is_some()
            || session.bot_id.is_some()
            || session.started_by.is_some()
            || !self.writes_titles(&session.harness)
        {
            return;
        }
        let Some(this) = self.this.upgrade() else {
            return;
        };
        let id = *id;
        {
            let mut chats = lock_recovering(&self.titles.asked);
            let asked = chats.entry(id).or_default();
            asked.times += 1;
            asked.waiting = true;
        }
        tokio::spawn(async move {
            let _ = this.title_from_app(&id, again, TitleSource::App).await;
            let replied = {
                let mut chats = lock_recovering(&this.titles.asked);
                let asked = chats.entry(id).or_default();
                asked.waiting = false;
                asked.replied
            };
            if replied {
                this.wants_better_title(&id);
            }
        });
    }

    /// Ask the chat's running App for a title and name the chat by it, where
    /// the name it has by then is not above `over`.
    async fn title_from_app(
        &self,
        id: &SessionId,
        again: bool,
        over: TitleSource,
    ) -> Result<Session, SupervisorError> {
        let app = self.harness_name(&self.session(id)?.harness);
        let about = about(&self.messages(id));
        if about.is_empty() {
            return Err(SupervisorError::Conflict(
                "There is no message yet to name this chat by.".into(),
            ));
        }
        let entry = self.entry(id).await?;
        // The driver is let go before the wait: a prompt or an interrupt
        // must not queue behind this answer.
        let asked = entry.driver.lock().await.ask_title(&about, again).await?;
        let Some(answer) = asked else {
            return Err(cannot_write(&app));
        };
        let failed = |why: &str| {
            SupervisorError::Conflict(format!("{app} could not write a title: {}", why.trim()))
        };
        let answer = match tokio::time::timeout(ANSWER_WAIT, answer).await {
            Ok(Ok(Ok(answer))) => answer,
            Ok(Ok(Err(why))) => return Err(failed(&why)),
            Ok(Err(_)) => return Err(failed("it stopped before it answered.")),
            Err(_) => return Err(failed("it took too long.")),
        };
        let title = written(&answer).ok_or_else(|| failed("its answer was not a title."))?;
        let Some(session) = self.name_from_app(id, &title, over) else {
            return self.session(id);
        };
        entry.driver.lock().await.keep_title(&title, again).await;
        Ok(session)
    }

    /// The user wants a new title, from all that was said by now. It replaces
    /// a name they typed too. An App that is not running is started for it,
    /// and sleeps again when nothing else is asked of it.
    pub async fn regenerate_title(
        self: &Arc<Self>,
        id: &SessionId,
    ) -> Result<Session, SupervisorError> {
        self.ensure_here(id)?;
        let session = self.session(id)?;
        if !self.writes_titles(&session.harness) {
            return Err(cannot_write(&self.harness_name(&session.harness)));
        }
        if !session.status.is_alive() {
            let slept = self.sleeps(id);
            self.wake(id, slept).await?;
        }
        self.title_from_app(id, true, TitleSource::User).await
    }

    /// Chats still called by their first message take the titles their Apps
    /// have saved, now and whenever those change.
    pub(crate) fn follow_saved_titles(self: &Arc<Self>, chats: &Arc<NativeChats>) {
        let supervisor = Arc::downgrade(self);
        let mut changed = chats.subscribe();
        let chats = Arc::downgrade(chats);
        tokio::spawn(async move {
            while changed.changed().await.is_ok() {
                let (Some(supervisor), Some(chats)) = (supervisor.upgrade(), Weak::upgrade(&chats))
                else {
                    return;
                };
                let adopted =
                    tokio::task::spawn_blocking(move || supervisor.adopt_saved_titles(&chats));
                let _ = adopted.await;
            }
        });
    }

    pub(crate) fn adopt_saved_titles(&self, chats: &NativeChats) {
        let titles = chats.app_titles();
        if titles.is_empty() {
            return;
        }
        let found: Vec<(SessionId, &String)> = self.with_store(|store| {
            store
                .sessions()
                .into_iter()
                .filter(|session| store.executes_here(session) && !chats.copy_pending(session))
                .filter(|session| {
                    store.title_source(&session.id) <= Some(TitleSource::FirstMessage)
                })
                .filter_map(|session| {
                    let conversation = session.harness_session_ref.clone()?;
                    let title = titles.get(&(session.harness.clone(), conversation))?;
                    Some((session.id, title))
                })
                .collect()
        });
        for (id, title) in found {
            self.name_from_app(&id, title, TitleSource::FirstMessage);
        }
    }
}

fn cannot_write(app: &str) -> SupervisorError {
    SupervisorError::Conflict(format!("{app} cannot write a title. Type a name instead."))
}

#[cfg(test)]
mod tests {
    use super::{ABOUT, about, plain, written};
    use openremote_core::{ChatMessage, MessageRole};

    fn message(role: MessageRole, text: &str) -> ChatMessage {
        serde_json::from_value(serde_json::json!({
            "id": "m", "turn": 0, "role": role, "text": text
        }))
        .unwrap()
    }

    #[test]
    fn a_title_is_asked_with_the_first_message_and_the_last_ones() {
        let (user, app) = (MessageRole::User, MessageRole::Assistant);
        let few = [
            message(user, " fix login "),
            message(user, ""),
            message(app, "Done"),
        ];
        assert_eq!(about(&few), "User: fix login\n\nAssistant: Done");
        assert_eq!(about(&[message(user, "  ")]), "");
        let mut many = vec![message(user, "the first")];
        many.extend((0..100).map(|n| message(app, &format!("{n} {}", "word ".repeat(100)))));
        many.push(message(user, "the last"));
        let about = about(&many);
        assert!(about.starts_with("User: the first\n\n[...]\n\nAssistant: "));
        assert!(about.ends_with("User: the last"));
        assert!(about.chars().count() < ABOUT + 100);
    }

    #[test]
    fn an_answer_that_goes_on_is_no_title() {
        assert_eq!(written("\n\"Fix login\"\n").as_deref(), Some("Fix login"));
        assert_eq!(written(&"I looked at it. ".repeat(20)), None);
        assert_eq!(written(" \n"), None);
    }

    #[test]
    fn an_apps_title_is_one_plain_line() {
        for (sent, title) in [
            ("Build rma.sh landing page", "Build rma.sh landing page"),
            ("  \"Fix the login page.\"\n", "Fix the login page"),
            ("“Fix the login page”", "Fix the login page"),
            ("**Fix the login page**", "Fix the login page"),
            ("Fix\nthe   login page.", "Fix the login page"),
            ("Rename `a` to `b`", "Rename `a` to `b`"),
            ("`a` and `b`", "`a` and `b`"),
            ("Wait for it...", "Wait for it..."),
        ] {
            assert_eq!(plain(sent).as_deref(), Some(title), "{sent}");
        }
        assert_eq!(plain(" \"\" "), None);
        assert_eq!(plain(&"a".repeat(500)).unwrap().len(), super::LONGEST);
    }
}

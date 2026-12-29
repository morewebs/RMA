//! What a chat is called. It starts as the first line of its first message and
//! takes the title its App writes for it, unless someone chose a name.

use std::sync::{Arc, Weak};

use openremote_core::{EventPayload, Session, SessionId, TitleSource};

use super::Supervisor;
use crate::native_chats::NativeChats;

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

#[cfg(test)]
mod tests {
    use super::plain;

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

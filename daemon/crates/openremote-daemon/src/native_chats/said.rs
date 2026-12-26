//! What was said in other Apps' chats, for Search. The records are read as the
//! view of an outside chat reads them, so what is found is what it shows.
use super::continued::converter;
use super::convert::{Step, written_at};
use super::provider::{AppKind, Entry, LogFile, Unpacked};
use super::{CatalogQuery, MAX_HISTORY_LINE, MAX_LOG_BYTES, NativeChats, tail};
use openremote_core::{MessageRole, SessionId, Store};
use std::io::{self, BufReader, ErrorKind, Read, Seek, SeekFrom};
use std::sync::Arc;

/// A listed chat's log.
#[derive(Clone)]
pub(crate) struct Log {
    catalog: Arc<NativeChats>,
    entry: Entry,
}

/// One message, as the chat's view names it.
pub(crate) struct Message {
    pub id: String,
    pub role: MessageRole,
    pub at: Option<i64>,
    pub text: String,
}

impl NativeChats {
    /// The logs of the chats on the list, the newest first. A log whose chat
    /// RMA has is not one of them: its messages are in that chat.
    pub fn listed(
        self: &Arc<Self>,
        store: &std::sync::Mutex<Store>,
        ledger: &crate::ledger::Ledger,
    ) -> Vec<Log> {
        let query = CatalogQuery {
            all: Some(true),
            whole: true,
            ..CatalogQuery::default()
        };
        let Ok(mut page) = self.snapshot(&query) else {
            return Vec::new();
        };
        if page.rows.is_empty() {
            return Vec::new();
        }
        let chats: Vec<SessionId> = {
            let store = crate::supervisor::lock_recovering(store);
            self.link_managed(&mut page, &store);
            let here = store.sessions().into_iter();
            here.filter(|s| store.executes_here(s))
                .map(|s| s.id)
                .collect()
        };
        // The ledger takes the store's lock itself.
        self.link_past(&mut page, &chats, ledger);
        let own = page.rows.into_iter();
        own.filter(|row| !row.managed && row.rma_session_id.is_none())
            .map(|row| Log {
                catalog: Arc::clone(self),
                entry: row.entry,
            })
            .collect()
    }

    /// Whether every source that is on has been looked through once.
    pub fn all_listed(&self) -> bool {
        let state = self.state();
        let mut on = state.enabled.iter();
        on.all(|id| !self.sources.contains_key(id) || state.seen.contains(id))
    }
}

impl Log {
    pub fn id(&self) -> &str {
        &self.entry.id
    }

    pub fn app(&self) -> &'static str {
        self.entry.app.key()
    }

    pub fn title(&self) -> &str {
        &self.entry.title
    }

    pub fn archived(&self) -> bool {
        self.entry.archived
    }

    pub fn updated_at(&self) -> u64 {
        self.entry.updated_at
    }

    pub fn size(&self) -> u64 {
        self.entry.size
    }

    /// Another number when the log is no longer the one it was, only longer.
    pub fn began(&self) -> u64 {
        let start = self.entry.generation.get(..16);
        let start = start.and_then(|start| u64::from_str_radix(start, 16).ok());
        let written_once = if self.entry.packed {
            self.entry.size
        } else {
            0
        };
        start.unwrap_or_default() ^ written_once ^ (u64::from(self.entry.conflict) << 63)
    }

    /// Whether the person still lets RMA read this App's chats.
    fn allowed(&self) -> bool {
        self.catalog.state().enabled.contains(&self.entry.source_id)
    }

    /// Gives `each` the messages from `from` on, and returns where the next
    /// record starts. The kind is `Interrupted` when the person turned the App
    /// off. A compressed log is never held whole.
    pub fn messages(&self, from: u64, mut each: impl FnMut(Message)) -> io::Result<u64> {
        let off = || io::Error::from(ErrorKind::Interrupted);
        let no = |_| io::Error::from(ErrorKind::InvalidData);
        if !self.allowed() {
            return Err(off());
        }
        if self.entry.conflict {
            // Its view cannot tell which copy is the chat either.
            return Err(ErrorKind::InvalidData.into());
        }
        let app = self.entry.app;
        let file = self.catalog.open_file(&self.entry).map_err(no)?;
        let mut log = LogFile::Plain(file);
        let end = if self.entry.packed {
            self.read(
                BufReader::new(Unpacked::new(log).take(MAX_LOG_BYTES)),
                None,
                0,
                &mut each,
            )?
        } else {
            let converter = converter(app, &mut log)?;
            log.seek(SeekFrom::Start(from))?;
            self.read(
                BufReader::with_capacity(256 * 1024, log),
                Some(converter),
                from,
                &mut each,
            )?
        };
        if !self.allowed() {
            return Err(off());
        }
        if self.entry.packed && end >= MAX_LOG_BYTES {
            return Err(ErrorKind::InvalidData.into());
        }
        Ok(end)
    }

    /// `converter` is None at the start of a log, whose first record says how
    /// the rest is to be read.
    fn read(
        &self,
        mut log: impl io::BufRead,
        mut converter: Option<super::convert::Converter>,
        from: u64,
        each: &mut impl FnMut(Message),
    ) -> io::Result<u64> {
        let app = self.entry.app;
        tail::lines(&mut log, from, MAX_HISTORY_LINE, |offset, line| {
            let first = converter.is_none();
            let record = line
                .filter(|line| first || may_speak(app, line))
                .and_then(|line| serde_json::from_slice(line).ok());
            let converter = converter
                .get_or_insert_with(|| super::convert::Converter::new(app, record.as_ref()));
            let Some(record) = record else {
                return true;
            };
            let at = written_at(&record);
            for (i, step) in converter.steps(Some(&record)).into_iter().enumerate() {
                let (role, text) = match step {
                    Step::User { text, .. } => (MessageRole::User, text),
                    Step::Assistant { text } => (MessageRole::Assistant, text),
                    _ => continue,
                };
                each(Message {
                    id: format!("native-{offset}-{i}"),
                    role,
                    at,
                    text,
                });
            }
            true
        })
    }
}

/// False only for a record that holds no message: most of a log is tool output,
/// which is not worth parsing. A quoted word inside a text has its quotes
/// escaped, so these are fields and values of the record itself.
fn may_speak(app: AppKind, line: &[u8]) -> bool {
    let Ok(line) = std::str::from_utf8(line) else {
        return true;
    };
    let has = |word: &str| line.contains(word);
    match app {
        AppKind::Codex => has("\"message\"") || has("\"UserMessage\"") || has("\"AgentMessage\""),
        // Words are a block of text, or all of the content.
        AppKind::Claude => has("\"text\"") || !(has("\"tool_result\"") || has("\"tool_use\"")),
    }
}

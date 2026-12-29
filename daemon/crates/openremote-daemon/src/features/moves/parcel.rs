//! A chat on its way, as one file: a manifest, the chat's history, its
//! pictures, and last the commits, which git reads to the end of the file.

use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::Path;

use openremote_core::{SessionId, TitleSource};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::history::{Dated, travels};
use super::repo::Repo;
use crate::plugins::hex;
use crate::supervisor::team::far::Order;

const MAGIC: &[u8; 8] = b"RMAMOVE1";
const MAX_MANIFEST: u64 = 4 * 1024 * 1024;
/// The largest picture or video a chat keeps, and some room.
const MAX_BLOB: u64 = 512 * 1024 * 1024;
/// What was said and done in a chat, without its pictures.
const MAX_HISTORY: u64 = 256 * 1024 * 1024;

/// The chat as it was, without what only means something on its own computer:
/// its accounts, its connections and the App's own conversation.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Chat {
    pub id: SessionId,
    pub harness: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub permission_mode: Option<String>,
    pub fast: bool,
    pub title: Option<String>,
    pub title_source: Option<TitleSource>,
    pub created_at: i64,
    pub last_prompt_at: Option<i64>,
    pub next_turn: u64,
}

/// The project's commits and unsaved changes.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Work {
    pub repo: Repo,
    /// A commit on top of `repo.head` that holds the unsaved changes. None:
    /// there were none.
    pub changes: Option<String>,
    /// The newest commit the other machine had. None: it had none.
    pub have: Option<String>,
    /// Where the chat's own branch began, for a chat in its own worktree.
    pub base_sha: Option<String>,
    pub base_branch: Option<String>,
    /// Whether commits follow in the file.
    pub packed: bool,
    /// Some of its files are kept with Git LFS, and did not come along.
    pub lfs: bool,
    /// How many files and folders git ignores, which stayed behind.
    pub stays: usize,
    /// Folders with a repository of their own, which stayed too.
    pub own_git: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Picture {
    pub sha: String,
    pub mime: String,
    pub size: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Manifest {
    pub chat: Chat,
    /// The machine it comes from, as the account names it.
    pub from: String,
    pub work: Option<Work>,
    /// Bytes of history, one event a line.
    pub history: u64,
    pub pictures: Vec<Picture>,
    /// It is a worker, and this is its task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<Order>,
}

/// Writes all but the commits, which git adds to the end.
pub(super) fn write(
    path: &Path,
    manifest: &mut Manifest,
    events: &[Dated],
    picture: impl Fn(&str) -> io::Result<Option<Vec<u8>>>,
) -> io::Result<()> {
    let mut history = Vec::new();
    for event in events {
        serde_json::to_writer(&mut history, event)?;
        history.push(b'\n');
    }
    manifest.history = history.len() as u64;
    if manifest.history > MAX_HISTORY {
        return Err(bad("this chat is too long to move"));
    }
    let file = File::create(path)?;
    openremote_core::fsx::restrict(path)?;
    let mut file = io::BufWriter::new(file);
    let head = serde_json::to_vec(manifest)?;
    file.write_all(MAGIC)?;
    file.write_all(&(head.len() as u64).to_be_bytes())?;
    file.write_all(&head)?;
    file.write_all(&history)?;
    for each in &manifest.pictures {
        let bytes = picture(&each.sha)?.filter(|bytes| bytes.len() as u64 == each.size);
        file.write_all(&bytes.ok_or_else(|| io::Error::other("a picture changed"))?)?;
    }
    file.flush()
}

/// An arrived parcel, read as far as the commits.
pub(super) struct Opened {
    pub manifest: Manifest,
    pub events: Vec<Dated>,
    /// Standing where the commits begin.
    pub rest: File,
}

fn bad(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why)
}

/// Reads a parcel another machine sent. `keep` is given each picture, whose
/// bytes are what their name says.
pub(super) fn open(
    path: &Path,
    mut keep: impl FnMut(&Picture, &[u8]) -> io::Result<()>,
) -> io::Result<Opened> {
    let mut file = BufReader::new(File::open(path)?);
    let mut start = [0u8; 16];
    file.read_exact(&mut start)?;
    let size = u64::from_be_bytes(start[8..].try_into().unwrap_or_default());
    if &start[..8] != MAGIC || size > MAX_MANIFEST {
        return Err(bad("this is not a chat on its way"));
    }
    let mut head = vec![0; size as usize];
    file.read_exact(&mut head)?;
    let manifest: Manifest = serde_json::from_slice(&head)?;
    if manifest.history > MAX_HISTORY {
        return Err(bad("the chat is too long"));
    }
    let mut events = Vec::new();
    let mut lines = (&mut file).take(manifest.history);
    let mut line = Vec::new();
    while lines.read_until(b'\n', &mut line)? > 0 {
        // A kind a newer RMA writes is left out, like one that does not travel.
        if let Ok(event) = serde_json::from_slice::<Dated>(&line) {
            if travels(&event.1) {
                events.push(event);
            }
        }
        line.clear();
    }
    if lines.limit() != 0 {
        return Err(bad("the chat's history is not whole"));
    }
    for each in &manifest.pictures {
        if each.size > MAX_BLOB {
            return Err(bad("a picture is too large"));
        }
        let mut bytes = vec![0; each.size as usize];
        file.read_exact(&mut bytes)?;
        if hex(&Sha256::digest(&bytes)) != each.sha {
            return Err(bad("a picture arrived damaged"));
        }
        keep(each, &bytes)?;
    }
    let at = file.stream_position()?;
    let mut rest = file.into_inner();
    rest.seek(SeekFrom::Start(at))?;
    Ok(Opened {
        manifest,
        events,
        rest,
    })
}

/// A file's size and sha256.
pub(super) fn measure(path: &Path) -> io::Result<(u64, String)> {
    let mut file = File::open(path)?;
    let mut hash = Sha256::new();
    let size = io::copy(&mut file, &mut hash)?;
    Ok((size, hex(&hash.finalize())))
}

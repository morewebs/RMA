use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};

use super::{Store, StoreError};
use crate::events::{Event, EventPayload};
use crate::ids::SessionId;

/// Just a line's sequence number: enough to follow a log's continuity
/// without parsing (or this build knowing) the whole event.
#[derive(serde::Deserialize)]
pub(super) struct SeqLine {
    pub(super) seq: u64,
}

/// The first sequence number in a window that opens in the middle of a line.
fn first_whole_seq(window: &[u8]) -> Option<u64> {
    window
        .split_inclusive(|b| *b == b'\n')
        .skip(1)
        .filter(|line| line.ends_with(b"\n"))
        .find_map(|line| serde_json::from_slice::<SeqLine>(line).ok())
        .map(|line| line.seq)
}

impl Store {
    /// A crash can tear the last line of a log, or land a batch in the log
    /// that state.json never recorded (the log is written first). Power
    /// loss can do the reverse - state.json's rewrite reached the disk
    /// while the log's append didn't - leaving `next_seq` past what the
    /// log really holds. A chat whose log skips sequence numbers wedges
    /// every peer pull on it forever (gap, pull, same gap, repeat), so a
    /// log must stay contiguous from its first line to its last: the torn
    /// tail is cut, anything after a discontinuity is cut (the discarded
    /// bytes move to an `events.jsonl.bad-<unix-ms>` sibling, never
    /// deleted), and `next_seq` settles on the log's true tail whichever
    /// side it was on.
    pub(super) fn heal_logs(&mut self) -> Result<bool, StoreError> {
        const TAIL: u64 = 64 * 1024;
        let ids: Vec<SessionId> = self.state.sessions.keys().copied().collect();
        let mut changed = false;
        for id in ids {
            let Ok(mut file) = fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(self.event_log(&id))
            else {
                continue;
            };
            let recorded = self.state.next_seq.get(&id).copied().unwrap_or(0);
            let len = file.metadata()?.len();
            if len == 0 {
                // A durably empty log that state credits with events is
                // the state-ahead case at its extreme: everything was lost.
                if recorded > 0 {
                    self.state.next_seq.insert(id, 0);
                    changed = true;
                }
                continue;
            }
            // Far enough back to hold a whole line and to reach what the
            // state recorded: a state that could not be saved for a while
            // misses more than the usual tail.
            let mut window = TAIL;
            let (start, mut tail) = loop {
                let start = len.saturating_sub(window);
                file.seek(SeekFrom::Start(start))?;
                let mut tail = Vec::new();
                file.read_to_end(&mut tail)?;
                if start == 0 || first_whole_seq(&tail).is_some_and(|seq| seq <= recorded) {
                    break (start, tail);
                }
                window = window.saturating_mul(4);
            };
            if tail.last() != Some(&b'\n') {
                match tail.iter().rposition(|b| *b == b'\n') {
                    Some(i) => {
                        file.set_len(start + i as u64 + 1)?;
                        tail.truncate(i + 1);
                    }
                    None if start == 0 => {
                        file.set_len(0)?;
                        tail.clear();
                    }
                    // A torn line longer than the window: readers skip it.
                    None => continue,
                }
                changed = true;
            }
            let (run_next, cut_at) = self.heal_log_window(&id, &tail, start, recorded)?;
            // `run_next` is the seq after the log's contiguous run - the
            // replay target when the state lagged, the rewind target when
            // it didn't.
            if let Some(run_next) = run_next.filter(|next| *next != recorded) {
                self.state.next_seq.insert(id, run_next);
                changed = true;
            }
            if let Some(cut_at) = cut_at {
                self.salvage_cut(&id, &mut file, cut_at)?;
                changed = true;
            }
        }
        Ok(changed)
    }

    /// Walk a healed window of one chat's log: apply to the state every
    /// event of the contiguous run at or past `recorded`, and report
    /// `(the seq after the run's last line, the file offset just past
    /// it)`. The offset is set only when something follows the run that
    /// it disowns - a line without a parsable seq, one that breaks the
    /// sequence, or one naming another chat - so the caller cuts there.
    /// `start` is the window's offset in the file; a window that opens
    /// mid-line skips that partial first line.
    fn heal_log_window(
        &mut self,
        id: &SessionId,
        window: &[u8],
        start: u64,
        recorded: u64,
    ) -> Result<(Option<u64>, Option<u64>), StoreError> {
        // An empty window that starts at 0 sees a whole empty log;
        // otherwise the log's tail is simply out of sight.
        if window.is_empty() {
            return Ok(((start == 0).then_some(0), None));
        }
        let mut expected: Option<u64> = None; // the seq the run wants next
        let mut run_next = None; // the seq after the run's last line so far
        let mut run_end = None; // the file offset just past that line
        let mut cut_at = None;
        let mut pos = start;
        let mut partial = start > 0;
        for segment in window.split_inclusive(|b| *b == b'\n') {
            let after = pos + segment.len() as u64;
            let line = match segment.strip_suffix(b"\n") {
                Some(_skipped) if partial => {
                    // The window's first bytes are half a line: skip them.
                    partial = false;
                    pos = after;
                    continue;
                }
                Some(line) => line,
                // Trailing bytes without a newline: the window ends
                // mid-line, so the run stops at its last complete line.
                // When the torn-tail pass already made that cut, the
                // salvage guard below makes landing on it a no-op (the
                // same boundary, nothing left to cut); when a window
                // arrives with its torn tail still in it, this is what
                // cuts it correctly. Do not remove the branch on the
                // assumption it cannot fire - it is the fallback that
                // keeps this function total over windows.
                None => {
                    cut_at = run_end;
                    break;
                }
            };
            pos = after;
            let text = match std::str::from_utf8(line) {
                Ok(text) => text,
                Err(_) => {
                    cut_at = run_end;
                    break;
                }
            };
            let seq = match serde_json::from_str::<SeqLine>(text) {
                Ok(SeqLine { seq }) => seq,
                // A line without a seq ends the reliable log.
                Err(_) => {
                    cut_at = run_end;
                    break;
                }
            };
            if expected.is_some_and(|want| seq != want) {
                // A skipped number: no peer can ever be sent the missing
                // range, so the run (and the log) ends before it.
                cut_at = run_end;
                break;
            }
            // Replay what the state never recorded. Events this build
            // doesn't know stay in the log; the state just skips them.
            if seq >= recorded {
                if let Ok(event) = serde_json::from_str::<Event>(text) {
                    if event.session_id != *id {
                        // A line naming another chat doesn't belong in
                        // this log; the run ends before it.
                        cut_at = run_end;
                        break;
                    }
                    self.apply(&event)?;
                }
            }
            expected = Some(seq + 1);
            run_next = Some(seq + 1);
            run_end = Some(after);
        }
        Ok((run_next, cut_at))
    }

    /// Cut a chat's log back to `cut_at`, keeping what leaves: the bytes
    /// past the cut are real message content (events past the contiguous
    /// run), so they are appended to an `events.jsonl.bad-<unix-ms>`
    /// sibling beside the log - cut from the log, never deleted.
    /// Appending (not renaming) lets more than one cut in the same open
    /// share a single recovery file, and re-deriving a cut that already
    /// landed is a no-op (`cut_at >= len`), so the heal passes stay
    /// idempotent.
    fn salvage_cut(
        &self,
        session_id: &SessionId,
        file: &mut fs::File,
        cut_at: u64,
    ) -> Result<(), StoreError> {
        let len = file.metadata()?.len();
        if cut_at >= len {
            return Ok(());
        }
        file.seek(SeekFrom::Start(cut_at))?;
        let mut discarded = Vec::new();
        file.read_to_end(&mut discarded)?;
        let bad = self
            .event_log(session_id)
            .with_file_name(format!("events.jsonl.bad-{}", crate::now_ms()));
        fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(bad)?
            .write_all(&discarded)?;
        file.set_len(cut_at)?;
        Ok(())
    }

    /// Chats the state doesn't know but whose logs exist on disk: a lost
    /// or quarantined state.json. Each log replays in full from its first
    /// line, re-deriving what its events carry. A log that doesn't open
    /// with `session.created` at seq 0 can't be re-derived and is left
    /// untouched.
    pub(super) fn discover_logs(&mut self) -> Result<bool, StoreError> {
        let Ok(entries) = fs::read_dir(self.dir.join("sessions")) else {
            return Ok(false);
        };
        let mut changed = false;
        for entry in entries.flatten() {
            let Some(id) = entry.file_name().to_str().and_then(SessionId::parse) else {
                continue;
            };
            if self.state.sessions.contains_key(&id) {
                continue;
            }
            if self.state.removed.contains(&id) {
                continue;
            }
            if self.state.tombstones.contains_key(&id) {
                // Deleted everywhere: its log can outlive its session
                // record (a delete interrupted by the filesystem leaves
                // the dir behind), but it never brings the chat back.
                eprintln!(
                    "warning: session {id} was deleted everywhere; its orphan log stays dormant"
                );
                continue;
            }
            let Ok(mut file) = fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(self.event_log(&id))
            else {
                eprintln!("warning: session {id} has a log the store can't read");
                continue;
            };
            let len = file.metadata()?.len();
            if len == 0 {
                continue;
            }
            file.seek(SeekFrom::Start(0))?;
            let mut raw = Vec::new();
            file.read_to_end(&mut raw)?;
            if raw.last() != Some(&b'\n') {
                match raw.iter().rposition(|b| *b == b'\n') {
                    Some(i) => {
                        file.set_len(i as u64 + 1)?;
                        raw.truncate(i + 1);
                        changed = true;
                    }
                    // One torn line: nothing to replay, nothing to cut.
                    None => {
                        file.set_len(0)?;
                        continue;
                    }
                }
            }
            // The whole file is the window, so the run must open with the
            // chat's own `session.created` - the event that re-inserts the
            // chat - or there is nothing to re-derive from.
            let opens_chat = raw
                .split(|b| *b == b'\n')
                .next()
                .and_then(|line| std::str::from_utf8(line).ok())
                .and_then(|text| serde_json::from_str::<Event>(text).ok())
                .is_some_and(|event| {
                    event.seq == 0
                        && event.session_id == id
                        && matches!(event.payload, EventPayload::SessionCreated { .. })
                });
            if !opens_chat {
                eprintln!(
                    "warning: session {id}'s log doesn't open with session.created; left as is"
                );
                continue;
            }
            let (run_next, cut_at) = self.heal_log_window(&id, &raw, 0, 0)?;
            if let Some(run_next) = run_next {
                self.state.next_seq.insert(id, run_next);
                if let Some(cut_at) = cut_at {
                    self.salvage_cut(&id, &mut file, cut_at)?;
                }
                changed = true;
            }
        }
        Ok(changed)
    }
}

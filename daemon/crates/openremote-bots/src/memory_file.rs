//! `MEMORY.md` as an agent sees it: the shortened form in a brief, pages of
//! the whole file, a record of which parts a chat has read, and the strict
//! reading of a Memory Upkeep reply.

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::hash::sha256_hex;

/// Maximum UTF-8 bytes of `MEMORY.md` included in a rendered Bot Brief.
pub const MAX_MEMORY_BYTES: usize = 8_000;
/// Bytes in one page of `MEMORY.md` when the caller does not say.
pub const MEMORY_PAGE_BYTES: usize = 8_000;
/// The bot tool that reads `MEMORY.md` in pages.
pub const MEMORY_READ_TOOL: &str = "bot_memory_read";

const MIN_PAGE_BYTES: usize = 64;
const UPKEEP_OPEN: &str = "<memory-md";
const UPKEEP_CLOSE: &str = "</memory-md>";

/// Identifies one exact content of `MEMORY.md`.
pub fn memory_fingerprint(memory_md: &str) -> String {
    sha256_hex(memory_md.as_bytes())
}

/// True when a brief shows all of `memory_md`.
pub fn memory_fits_brief(memory_md: &str) -> bool {
    memory_md.trim_end().len() <= MAX_MEMORY_BYTES
}

pub(crate) fn floor_boundary(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// The byte ranges of `memory_md` a brief shows: the opening up to `.0` and the
/// newest part from `.1` on. New facts are appended, so the middle is what goes.
/// `None` when it all fits.
pub(crate) fn hidden_range(memory_md: &str, max_bytes: usize) -> Option<(usize, usize)> {
    let end = memory_md.trim_end().len();
    if end <= max_bytes {
        return None;
    }
    // The opening is the text before the second heading, within a quarter of
    // the room.
    let limit = max_bytes / 4;
    let mut opening = 0;
    let mut seen_text = false;
    for line in memory_md.split_inclusive('\n') {
        if seen_text && line.starts_with('#') {
            break;
        }
        seen_text |= !line.trim().is_empty();
        if opening + line.len() > limit {
            if opening == 0 {
                opening = floor_boundary(memory_md, limit);
            }
            break;
        }
        opening += line.len();
    }

    let room = max_bytes - opening;
    let mut newest = end - room;
    while !memory_md.is_char_boundary(newest) {
        newest += 1;
    }
    // Start on a whole line unless that would waste half of the room.
    if !memory_md[..newest].ends_with('\n') {
        if let Some(next) = memory_md[newest..end].find('\n') {
            if next < room / 2 {
                newest += next + 1;
            }
        }
    }
    Some((opening, newest))
}

/// One page of `MEMORY.md`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MemoryPage {
    pub text: String,
    /// Byte offset of the first byte of `text` in the file.
    pub start: usize,
    /// Byte offset just past `text`.
    pub end: usize,
    pub total_bytes: usize,
    /// Where the next page starts, or `None` at the end of the file.
    pub next_offset: Option<usize>,
    /// [`memory_fingerprint`] of the file this page was cut from.
    pub fingerprint: String,
}

/// Cuts the page starting at byte `offset`, ending on a whole line where it can.
pub fn memory_page(memory_md: &str, offset: usize, max_bytes: usize) -> MemoryPage {
    let total = memory_md.len();
    let start = floor_boundary(memory_md, offset);
    let mut end = floor_boundary(
        memory_md,
        start.saturating_add(max_bytes.max(MIN_PAGE_BYTES)),
    );
    if end < total {
        if let Some(newline) = memory_md[start..end].rfind('\n') {
            end = start + newline + 1;
        }
    }
    MemoryPage {
        text: memory_md[start..end].to_string(),
        start,
        end,
        total_bytes: total,
        next_offset: (end < total).then_some(end),
        fingerprint: memory_fingerprint(memory_md),
    }
}

/// Which parts of one version of `MEMORY.md` a chat has been shown. Replacing
/// the file from a partial view would delete the parts never seen.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct MemoryView {
    fingerprint: String,
    seen: Vec<(usize, usize)>,
}

impl MemoryView {
    /// The view of a chat whose brief carried `memory_md`.
    pub fn of_brief(memory_md: &str) -> Self {
        let end = memory_md.len();
        Self {
            fingerprint: memory_fingerprint(memory_md),
            seen: match hidden_range(memory_md, MAX_MEMORY_BYTES) {
                None => vec![(0, end)],
                Some((opening, newest)) => vec![(0, opening), (newest, end)],
            },
        }
    }

    /// The view of a chat that knows every byte, such as one that just wrote it.
    pub fn of_whole(memory_md: &str) -> Self {
        Self {
            fingerprint: memory_fingerprint(memory_md),
            seen: vec![(0, memory_md.len())],
        }
    }

    /// Adds a page the chat was given. A page of a changed file starts afresh.
    pub fn note_page(&mut self, page: &MemoryPage) {
        self.join(&Self {
            fingerprint: page.fingerprint.clone(),
            seen: vec![(page.start, page.end)],
        });
    }

    /// Adds what `other` shows. One of a changed file takes this one's place.
    pub fn join(&mut self, other: &Self) {
        if self.fingerprint != other.fingerprint {
            self.clone_from(other);
            return;
        }
        self.seen.extend_from_slice(&other.seen);
        self.seen.sort_unstable();
        let mut merged: Vec<(usize, usize)> = Vec::with_capacity(self.seen.len());
        for (start, end) in self.seen.drain(..) {
            match merged.last_mut() {
                Some(last) if start <= last.1 => last.1 = last.1.max(end),
                _ => merged.push((start, end)),
            }
        }
        self.seen = merged;
    }

    /// The chat added to the end of the file, which was `before` and is now
    /// `after`: it knows what it wrote beside what it had seen.
    pub fn note_append(&mut self, before: &str, after: &str) {
        if before.trim().is_empty() {
            *self = Self::of_whole(after);
        } else if self.fingerprint == memory_fingerprint(before) && after.starts_with(before) {
            self.fingerprint = memory_fingerprint(after);
            self.join(&Self {
                fingerprint: self.fingerprint.clone(),
                seen: vec![(before.len(), after.len())],
            });
        }
    }

    /// Where the first part of `memory_md` the chat has not been shown starts;
    /// `None` when it has been shown all of it as it is now.
    pub fn first_unseen(&self, memory_md: &str) -> Option<usize> {
        if self.fingerprint != memory_fingerprint(memory_md) {
            return Some(0);
        }
        match self.seen.first() {
            Some((0, end)) if *end >= memory_md.trim_end().len() => None,
            Some((0, end)) => Some(*end),
            _ => Some(0),
        }
    }

    /// True when the chat has been shown all of `memory_md` as it is now.
    pub fn is_whole(&self, memory_md: &str) -> bool {
        self.first_unseen(memory_md).is_none()
    }
}

/// Whether a chat may replace all of `memory_md`: only when it has seen the
/// whole file as it is now. With no record of what it saw, a file that fits a
/// brief may be replaced, since any brief showed all of it.
pub fn may_replace_memory(memory_md: &str, view: Option<&MemoryView>) -> bool {
    view.map_or_else(|| memory_fits_brief(memory_md), |v| v.is_whole(memory_md))
}

/// Why a Memory Upkeep reply was not saved.
#[derive(Clone, Debug, Eq, Error, PartialEq)]
pub enum UpkeepRefusal {
    #[error("the reply has no complete marked MEMORY.md block")]
    NoBlock,
    #[error("the reply has more than one marked MEMORY.md block")]
    SeveralBlocks,
    #[error("the new MEMORY.md is empty")]
    Empty,
    #[error("the new MEMORY.md is {bytes} bytes, over the limit of {max}")]
    TooLarge { bytes: usize, max: usize },
    #[error("MEMORY.md changed after this upkeep started")]
    Stale,
}

/// The line that must open the new file in an upkeep reply. It names the
/// version of the file the reply is based on.
pub(crate) fn upkeep_opening_line(memory_md: &str) -> String {
    format!(
        "{UPKEEP_OPEN} base=\"{}\">",
        &memory_fingerprint(memory_md)[..12]
    )
}

/// Reads the new `MEMORY.md` out of a Memory Upkeep reply. `current` is the
/// file as it is now. Anything that is not exactly one complete, non-empty
/// block of sane size, made from `current`, is refused.
pub fn parse_upkeep_reply(reply: &str, current: &str) -> Result<String, UpkeepRefusal> {
    let mut opened: Option<(&str, usize)> = None;
    let mut closed: Option<usize> = None;
    let mut at = 0;
    for raw_line in reply.split_inclusive('\n') {
        let line = raw_line.trim();
        if line.starts_with(UPKEEP_OPEN) && line.ends_with('>') {
            if opened.is_some() {
                return Err(UpkeepRefusal::SeveralBlocks);
            }
            opened = Some((line, at + raw_line.len()));
        } else if line == UPKEEP_CLOSE {
            if opened.is_none() {
                return Err(UpkeepRefusal::NoBlock);
            }
            if closed.is_some() {
                return Err(UpkeepRefusal::SeveralBlocks);
            }
            closed = Some(at);
        }
        at += raw_line.len();
    }
    let (Some((opening, start)), Some(end)) = (opened, closed) else {
        return Err(UpkeepRefusal::NoBlock);
    };
    // A second opening after the close was refused above, so start <= end.
    let content = reply[start..end].trim();
    if opening != upkeep_opening_line(current) {
        return Err(UpkeepRefusal::Stale);
    }
    if content.is_empty() {
        return Err(UpkeepRefusal::Empty);
    }
    // Upkeep tidies. It has no reason to grow a file that is already long.
    let max = current.len().max(MAX_MEMORY_BYTES);
    if content.len() > max {
        return Err(UpkeepRefusal::TooLarge {
            bytes: content.len(),
            max,
        });
    }
    Ok(format!("{content}\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn long_memory() -> String {
        let mut text = String::from("# Memory\nOwner is Ana.\n\n## Facts\n");
        for i in 0..900 {
            text.push_str(&format!("- fact {i} 🍀\n"));
        }
        text
    }

    #[test]
    fn a_long_file_loses_its_middle_and_keeps_opening_and_newest() {
        let text = long_memory();
        let (opening, newest) = hidden_range(&text, MAX_MEMORY_BYTES).unwrap();
        assert_eq!(&text[..opening], "# Memory\nOwner is Ana.\n\n");
        assert!(text[newest..].starts_with("- fact "));
        assert!(text[newest..].ends_with("- fact 899 🍀\n"));
        assert!(opening + text.trim_end().len() - newest <= MAX_MEMORY_BYTES);
        assert_eq!(hidden_range("short", MAX_MEMORY_BYTES), None);
    }

    #[test]
    fn a_file_of_one_endless_line_is_still_cut_cleanly() {
        let text = "🍀".repeat(10_000);
        let (opening, newest) = hidden_range(&text, MAX_MEMORY_BYTES).unwrap();
        assert!(opening > 0 && opening < newest);
        assert!(text.is_char_boundary(opening) && text.is_char_boundary(newest));
    }

    #[test]
    fn pages_join_back_into_the_whole_file() {
        for text in [long_memory(), "🍀".repeat(5_000), String::new()] {
            let (mut joined, mut offset) = (String::new(), 0);
            loop {
                let page = memory_page(&text, offset, 1_000);
                assert!(page.text.len() <= 1_000);
                joined.push_str(&page.text);
                match page.next_offset {
                    Some(next) => {
                        assert!(next > offset);
                        offset = next;
                    }
                    None => break,
                }
            }
            assert_eq!(joined, text);
        }
        assert_eq!(memory_page("abc", 99, 1_000).text, "");
    }

    #[test]
    fn replacing_a_long_file_needs_the_hidden_part_read_first() {
        let text = long_memory();
        assert!(!may_replace_memory(&text, None));
        let mut view = MemoryView::of_brief(&text);
        assert!(!may_replace_memory(&text, Some(&view)));
        let (mut offset, hidden_end) = hidden_range(&text, MAX_MEMORY_BYTES).unwrap();
        while offset < hidden_end {
            let page = memory_page(&text, offset, 2_000);
            offset = page.end;
            view.note_page(&page);
        }
        assert!(may_replace_memory(&text, Some(&view)));

        // Someone else added a fact, so that view is no longer the whole file.
        let grown = format!("{text}- one more\n");
        assert!(!may_replace_memory(&grown, Some(&view)));
        view.note_page(&memory_page(&grown, grown.len() - 5, 100));
        assert!(!may_replace_memory(&grown, Some(&view)));
        assert!(may_replace_memory(
            &grown,
            Some(&MemoryView::of_whole(&grown))
        ));
        assert!(may_replace_memory("- small\n", None));
        // A short file that changed after the chat saw it is not the one it knows.
        let seen = MemoryView::of_brief("- small\n");
        assert!(may_replace_memory("- small\n", Some(&seen)));
        assert!(!may_replace_memory("- small\n- new\n", Some(&seen)));
    }

    #[test]
    fn a_view_says_where_to_read_on_and_keeps_up_with_the_chats_own_facts() {
        let text = long_memory();
        let (opening, newest) = hidden_range(&text, MAX_MEMORY_BYTES).unwrap();
        let mut view = MemoryView::of_brief(&text);
        assert_eq!(view.first_unseen(&text), Some(opening));
        // A fact of its own hides nothing it had seen, and shows nothing more.
        let grown = format!("{text}- one more\n");
        view.note_append(&text, &grown);
        assert_eq!(view.first_unseen(&grown), Some(opening));
        view.note_page(&memory_page(&grown, opening, newest - opening + 100));
        assert!(view.is_whole(&grown));
        // The same brief again does not take back what was read since.
        view.join(&MemoryView::of_brief(&grown));
        assert!(view.is_whole(&grown));

        // Its own fact on top of one it never saw.
        let theirs = format!("{grown}- theirs\n");
        let both = format!("{theirs}- mine\n");
        view.note_append(&theirs, &both);
        assert_eq!(view.first_unseen(&both), Some(0));

        // The first facts of an empty file are all its own.
        let mut view = MemoryView::default();
        assert_eq!(view.first_unseen("- a\n"), Some(0));
        view.note_append("\n", "- a\n");
        assert!(view.is_whole("- a\n"));
    }

    #[test]
    fn an_upkeep_reply_is_taken_only_when_it_is_whole_and_current() {
        let current = "- old\n- older\n";
        let open = upkeep_opening_line(current);
        let read = |reply: &str| parse_upkeep_reply(reply, current);
        assert_eq!(
            read(&format!("Tidied.\n{open}\n# Memory\n- old\n</memory-md>\n")),
            Ok("# Memory\n- old\n".to_string())
        );
        assert_eq!(
            read(&format!("{open}\r\n- old\r\n</memory-md>")).as_deref(),
            Ok("- old\n")
        );
        assert_eq!(read("- old\n"), Err(UpkeepRefusal::NoBlock));
        assert_eq!(
            read(&format!("{open}\n- cut off")),
            Err(UpkeepRefusal::NoBlock)
        );
        assert_eq!(
            read(&format!("</memory-md>\n{open}\n- old")),
            Err(UpkeepRefusal::NoBlock)
        );
        assert_eq!(
            read(&format!("{open}\n \n</memory-md>")),
            Err(UpkeepRefusal::Empty)
        );
        let block = format!("{open}\n- a\n</memory-md>\n");
        assert_eq!(
            read(&format!("{block}{block}")),
            Err(UpkeepRefusal::SeveralBlocks)
        );
        assert_eq!(
            read(&format!("{block}</memory-md>\n")),
            Err(UpkeepRefusal::SeveralBlocks)
        );
        assert_eq!(
            read("<memory-md>\n- a\n</memory-md>"),
            Err(UpkeepRefusal::Stale)
        );
        assert_eq!(
            parse_upkeep_reply(&block, "- changed\n"),
            Err(UpkeepRefusal::Stale)
        );
        assert!(matches!(
            read(&format!("{open}\n{}\n</memory-md>", "x".repeat(9_000))),
            Err(UpkeepRefusal::TooLarge { .. })
        ));
    }
}

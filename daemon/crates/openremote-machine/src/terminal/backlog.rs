//! What a terminal wrote, kept so that a console that comes back, or a second
//! one, sees it too. Places in it count from the terminal's first byte.

use std::collections::VecDeque;

use super::scan::Scan;

const KEEP: usize = 1024 * 1024;
/// How much more may go so that what stays begins with a new line.
const LINE: usize = 16 * 1024;

#[derive(Default)]
pub(super) struct Backlog {
    held: VecDeque<u8>,
    start: u64,
    /// The modes that hold where `held` begins.
    before: Scan,
}

pub(super) struct Piece {
    /// Not what was asked for: what lies before is gone, or never was, and a
    /// screen has to be drawn from here.
    pub afresh: bool,
    pub from: u64,
    pub next: u64,
    pub bytes: Vec<u8>,
}

impl Backlog {
    pub fn end(&self) -> u64 {
        self.start + self.held.len() as u64
    }

    pub fn push(&mut self, bytes: &[u8]) {
        self.held.extend(bytes);
        let extra = self.held.len().saturating_sub(KEEP);
        if extra == 0 {
            return;
        }
        let mut gone = 0;
        while let Some(byte) = self.held.pop_front() {
            self.before.byte(byte);
            gone += 1;
            if gone >= extra
                && self.before.is_whole()
                && (byte == b'\n' || (gone >= extra + LINE && self.starts_a_letter()))
            {
                break;
            }
        }
        self.start += gone as u64;
    }

    /// Whether what is held begins with a whole character.
    fn starts_a_letter(&self) -> bool {
        self.held.front().is_none_or(|b| b & 0xc0 != 0x80)
    }

    /// Up to `most` bytes after `from`; from as early as there is without it.
    pub fn read(&self, from: Option<u64>, most: usize) -> Piece {
        let known = from.filter(|at| (self.start..=self.end()).contains(at));
        let at = known.unwrap_or(self.start);
        let skip = usize::try_from(at - self.start).unwrap_or(self.held.len());
        let mut bytes = if known.is_none() {
            self.before.modes()
        } else {
            Vec::new()
        };
        let left = self.held.len().saturating_sub(skip).min(most);
        bytes.extend(self.held.range(skip..skip + left));
        Piece {
            afresh: known.is_none(),
            from: at,
            next: at + left as u64,
            bytes,
        }
    }
}

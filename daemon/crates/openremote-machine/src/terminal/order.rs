//! Keystrokes in the order they were typed, each once. A console sends the
//! next before the last is answered, and sends again what was not answered.

use std::collections::{BTreeMap, HashMap};
use std::time::Instant;

const MOST_WRITERS: usize = 32;
/// Parts of one writer that wait for an earlier one.
const MOST_WAITING: usize = 64;

struct Writer {
    next: u64,
    waiting: BTreeMap<u64, Vec<u8>>,
    seen: Instant,
}

#[derive(Default)]
pub(super) struct Order {
    writers: HashMap<String, Writer>,
}

impl Order {
    /// What may be written now that this part came. A writer nobody knows
    /// begins with whatever it sends first.
    pub fn take(&mut self, writer: &str, number: u64, bytes: Vec<u8>) -> Vec<Vec<u8>> {
        if !self.writers.contains_key(writer) {
            if self.writers.len() >= MOST_WRITERS {
                let oldest = self.writers.iter().min_by_key(|(_, w)| w.seen);
                if let Some(oldest) = oldest.map(|(name, _)| name.clone()) {
                    self.writers.remove(&oldest);
                }
            }
            self.writers.insert(
                writer.to_owned(),
                Writer {
                    next: number,
                    waiting: BTreeMap::new(),
                    seen: Instant::now(),
                },
            );
        }
        let Some(held) = self.writers.get_mut(writer) else {
            return Vec::new();
        };
        held.seen = Instant::now();
        if number == held.next || (number > held.next && held.waiting.len() < MOST_WAITING) {
            held.waiting.insert(number, bytes);
        }
        let mut ready = Vec::new();
        while let Some(bytes) = held.waiting.remove(&held.next) {
            held.next += 1;
            ready.push(bytes);
        }
        ready
    }

    /// The number this writer is expected to send next.
    pub fn next(&self, writer: &str) -> u64 {
        self.writers.get(writer).map_or(0, |held| held.next)
    }
}

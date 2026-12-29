//! Reads what a shell writes for the little that has to be known about it
//! without drawing it: its title, its folder, and the modes it switched on.

use std::collections::BTreeMap;

/// Longer than any title or path, shorter than a picture sent in an escape.
const MOST_TEXT: usize = 4096;

#[derive(Default)]
enum At {
    #[default]
    Text,
    Escape,
    /// `ESC [` and what followed so far.
    Csi(Vec<u8>),
    /// `ESC ]` and what followed so far.
    Osc(Vec<u8>),
    OscEscape(Vec<u8>),
    /// A string nobody here reads, up to its end.
    Skip,
    SkipEscape,
    /// One more byte belongs to the escape, such as `B` in `ESC ( B`.
    One,
}

#[derive(Default)]
pub(super) struct Scan {
    at: At,
    /// Private modes by number, as last set or reset.
    modes: BTreeMap<u16, bool>,
    /// The application keypad.
    keypad: bool,
    pub title: Option<String>,
    /// What OSC 7 last named, as it was sent.
    pub folder: Option<String>,
}

impl Scan {
    /// Between two escapes, so the bytes after this one can be read alone.
    pub fn is_whole(&self) -> bool {
        matches!(self.at, At::Text)
    }

    pub fn read(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.byte(*byte);
        }
    }

    pub fn byte(&mut self, byte: u8) {
        self.at = match (std::mem::take(&mut self.at), byte) {
            // CAN and SUB end any escape.
            (_, 0x18 | 0x1a) => At::Text,
            (At::Text, 0x1b) | (At::Escape, 0x1b) | (At::Csi(_), 0x1b) | (At::One, 0x1b) => {
                At::Escape
            }
            (At::Text, _) | (At::One, _) => At::Text,
            (At::Escape, b'[') => At::Csi(Vec::new()),
            (At::Escape, b']') => At::Osc(Vec::new()),
            (At::Escape, b'P' | b'X' | b'^' | b'_') => At::Skip,
            (At::Escape, b' '..=b'/') => At::One,
            (At::Escape, _) => {
                match byte {
                    b'=' => self.keypad = true,
                    b'>' => self.keypad = false,
                    // A full reset.
                    b'c' => {
                        self.modes.clear();
                        self.keypad = false;
                    }
                    _ => {}
                }
                At::Text
            }
            (At::Csi(held), 0x40..=0x7e) => {
                self.csi(&held, byte);
                At::Text
            }
            (At::Csi(mut held), _) => {
                if held.len() < 64 {
                    held.push(byte);
                }
                At::Csi(held)
            }
            (At::Osc(held), 0x07) => {
                self.osc(&held);
                At::Text
            }
            (At::Osc(held), 0x1b) => At::OscEscape(held),
            (At::Osc(mut held), _) => {
                if held.len() < MOST_TEXT {
                    held.push(byte);
                }
                At::Osc(held)
            }
            (At::OscEscape(held), b'\\') => {
                self.osc(&held);
                At::Text
            }
            // Not its end after all: a new escape began.
            (At::OscEscape(_), _) => {
                self.at = At::Escape;
                self.byte(byte);
                return;
            }
            (At::Skip, 0x1b) | (At::SkipEscape, 0x1b) => At::SkipEscape,
            // Only DCS and the like get here, and BEL does not end those.
            (At::Skip, _) => At::Skip,
            (At::SkipEscape, b'\\') => At::Text,
            (At::SkipEscape, _) => At::Skip,
        };
    }

    fn csi(&mut self, held: &[u8], end: u8) {
        let Some(numbers) = held.strip_prefix(b"?") else {
            // A soft reset.
            if end == b'p' && held == b"!" {
                self.modes.clear();
                self.keypad = false;
            }
            return;
        };
        let on = match end {
            b'h' => true,
            b'l' => false,
            _ => return,
        };
        for number in numbers.split(|b| *b == b';') {
            let number = std::str::from_utf8(number)
                .ok()
                .and_then(|n| n.parse().ok())
                // Holding the picture still is for a moment, not a mode.
                .filter(|number| *number != 2026);
            if let Some(number) = number {
                self.modes.insert(number, on);
            }
        }
    }

    fn osc(&mut self, held: &[u8]) {
        let mut parts = held.splitn(2, |b| *b == b';');
        let (Some(kind), Some(text)) = (parts.next(), parts.next()) else {
            return;
        };
        let text = String::from_utf8_lossy(text);
        let text: String = text.chars().filter(|c| !c.is_control()).collect();
        match kind {
            b"0" | b"2" => self.title = Some(text).filter(|t| !t.trim().is_empty()),
            b"7" => self.folder = Some(text),
            _ => {}
        }
    }

    /// Puts a fresh terminal into the modes that hold here.
    pub fn modes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        // The other screen first: what follows belongs to it.
        let screens = [47, 1047, 1049];
        let mut say = |number: &u16, on: &bool| {
            let end = if *on { 'h' } else { 'l' };
            out.extend_from_slice(format!("\x1b[?{number}{end}").as_bytes());
        };
        for (number, on) in &self.modes {
            if screens.contains(number) && *on {
                say(number, on);
            }
        }
        for (number, on) in &self.modes {
            if !screens.contains(number) {
                say(number, on);
            }
        }
        if self.keypad {
            out.extend_from_slice(b"\x1b=");
        }
        out
    }
}

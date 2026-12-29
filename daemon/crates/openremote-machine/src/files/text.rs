//! Text files as agents see them, and back to the bytes they came from.

use std::ops::Range;
use std::time::{Duration, Instant};

use similar::{Algorithm, DiffTag, capture_diff_slices_deadline};

/// Longest line shown whole.
pub(super) const LINE_CHARS: usize = 2_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Encoding {
    Utf8 {
        bom: bool,
    },
    Utf16 {
        little: bool,
        bom: bool,
    },
    /// Neither UTF-8 nor UTF-16: every byte still maps to one character.
    Windows1252,
}

pub(super) struct Decoded {
    pub text: String,
    pub encoding: Encoding,
    /// Whether encoding the text again gives the same bytes.
    pub exact: bool,
}

/// The text in `bytes`, or `None` when they are not text.
pub(super) fn decode(bytes: &[u8]) -> Option<Decoded> {
    if let Some(rest) = bytes.strip_prefix(b"\xEF\xBB\xBF") {
        return decode_utf8(rest, true);
    }
    if let Some(rest) = bytes.strip_prefix(b"\xFF\xFE") {
        return Some(decode_utf16(rest, true, true));
    }
    if let Some(rest) = bytes.strip_prefix(b"\xFE\xFF") {
        return Some(decode_utf16(rest, false, true));
    }
    if bytes.contains(&0) {
        let little = bare_utf16(bytes)?;
        let decoded = decode_utf16(bytes, little, false);
        return decoded.exact.then_some(decoded);
    }
    decode_utf8(bytes, false).or_else(|| {
        let odd = bytes
            .iter()
            .filter(|b| **b < 0x20 && !matches!(b, 8..=13 | 27))
            .count();
        (odd * 100 <= bytes.len()).then(|| Decoded {
            text: encoding_rs::WINDOWS_1252
                .decode_without_bom_handling(bytes)
                .0
                .into_owned(),
            encoding: Encoding::Windows1252,
            exact: true,
        })
    })
}

fn decode_utf8(bytes: &[u8], bom: bool) -> Option<Decoded> {
    let text = std::str::from_utf8(bytes).ok()?.to_string();
    (!text.contains('\0')).then_some(Decoded {
        text,
        encoding: Encoding::Utf8 { bom },
        exact: true,
    })
}

fn decode_utf16(bytes: &[u8], little: bool, bom: bool) -> Decoded {
    let encoding = if little {
        encoding_rs::UTF_16LE
    } else {
        encoding_rs::UTF_16BE
    };
    let (text, errors) = encoding.decode_without_bom_handling(bytes);
    Decoded {
        text: text.into_owned(),
        encoding: Encoding::Utf16 { little, bom },
        exact: !errors,
    }
}

/// UTF-16 without a mark: mostly Latin text has its zero bytes on one side.
/// `Some(true)` is little endian.
fn bare_utf16(bytes: &[u8]) -> Option<bool> {
    if bytes.len() % 2 != 0 {
        return None;
    }
    let sample = &bytes[..bytes.len().min(8192)];
    let zeros = |side: usize| {
        sample
            .iter()
            .skip(side)
            .step_by(2)
            .filter(|b| **b == 0)
            .count()
    };
    let (first, second) = (zeros(0), zeros(1));
    let most = sample.len() / 2 * 7 / 10;
    match (first, second) {
        (0, n) if n > most => Some(true),
        (n, 0) if n > most => Some(false),
        _ => None,
    }
}

impl Encoding {
    pub fn encode(self, text: &str) -> Result<Vec<u8>, String> {
        match self {
            Self::Utf8 { bom } => {
                let mut out = if bom {
                    b"\xEF\xBB\xBF".to_vec()
                } else {
                    Vec::new()
                };
                out.extend_from_slice(text.as_bytes());
                Ok(out)
            }
            Self::Utf16 { little, bom } => {
                let mark = bom.then_some(0xFEFF_u16);
                let units = mark.into_iter().chain(text.encode_utf16());
                Ok(units
                    .flat_map(|unit| {
                        if little {
                            unit.to_le_bytes()
                        } else {
                            unit.to_be_bytes()
                        }
                    })
                    .collect())
            }
            Self::Windows1252 => {
                let (bytes, _, missing) = encoding_rs::WINDOWS_1252.encode(text);
                if missing {
                    return Err("The file is in the Windows-1252 encoding, which cannot hold a character in the new text. Use plain characters instead.".into());
                }
                Ok(bytes.into_owned())
            }
        }
    }

    /// Its name, for all but UTF-8.
    pub fn name(self) -> Option<&'static str> {
        match self {
            Self::Utf8 { .. } => None,
            Self::Utf16 { .. } => Some("UTF-16"),
            Self::Windows1252 => Some("Windows-1252"),
        }
    }

    /// Said once under a Read, when it is worth knowing.
    pub fn note(self) -> Option<&'static str> {
        match self {
            Self::Utf8 { .. } => None,
            Self::Utf16 { .. } => Some("The file is UTF-16; edits keep that."),
            Self::Windows1252 => Some(
                "The file is not UTF-8 and was read as Windows-1252; edits keep its other bytes.",
            ),
        }
    }
}

/// Text with LF line ends that remembers which lines ended in CRLF.
pub(super) struct Lf {
    pub text: String,
    /// Where in `text` the LFs that followed a CR are.
    cr: Vec<usize>,
    /// Counted once: a change to many places asks for each of them.
    mostly_crlf: bool,
}

impl Lf {
    pub fn new(original: &str) -> Self {
        let mut text = String::with_capacity(original.len());
        let mut cr = Vec::new();
        let mut from = 0;
        for (at, _) in original.match_indices("\r\n") {
            text.push_str(&original[from..at]);
            cr.push(text.len());
            from = at + 1;
        }
        text.push_str(&original[from..]);
        let lines = text.bytes().filter(|b| *b == b'\n').count();
        let mostly_crlf = cr.len() * 2 > lines;
        Self {
            text,
            cr,
            mostly_crlf,
        }
    }

    /// Where in the original text an offset into `text` is. An offset at a
    /// line end is before its CR.
    pub fn original(&self, at: usize) -> usize {
        at + self.cr.partition_point(|lf| *lf < at)
    }

    /// The line end to use in place of `range`: its own, or the file's usual.
    pub fn line_end(&self, range: Range<usize>) -> &'static str {
        let crlf = match self.text[range.clone()].find('\n') {
            Some(at) => self.cr.binary_search(&(range.start + at)).is_ok(),
            None => self.mostly_crlf,
        };
        if crlf { "\r\n" } else { "\n" }
    }

    pub fn mostly_crlf(&self) -> bool {
        self.mostly_crlf
    }
}

/// `text` split as an editor numbers it: no extra line after a final newline.
pub(super) fn lines(text: &str) -> Vec<&str> {
    text.split_inclusive('\n')
        .map(|line| {
            let line = line.strip_suffix('\n').unwrap_or(line);
            line.strip_suffix('\r').unwrap_or(line)
        })
        .collect()
}

/// The first `most` characters, and how many there were when that cut any.
pub(super) fn cut(text: &str, most: usize) -> (&str, Option<usize>) {
    match text.char_indices().nth(most) {
        Some((at, _)) => (&text[..at], Some(text.chars().count())),
        None => (text, None),
    }
}

/// One line in `cat -n` style. `number` counts from 1.
pub(super) fn numbered(number: usize, line: &str) -> String {
    match cut(line, LINE_CHARS) {
        (line, None) => format!("{number:>6}\t{line}\n"),
        (line, Some(all)) => {
            format!("{number:>6}\t{line}... [line cut: {all} characters in all]\n")
        }
    }
}

/// What changed between two texts, by line.
#[derive(Default)]
pub(super) struct Changes {
    pub added: usize,
    pub removed: usize,
    /// Changed lines of the new text, counting from 0. A pure removal is an
    /// empty range.
    pub places: Vec<Range<usize>>,
}

pub(super) fn changes(before: &str, after: &str) -> Changes {
    let old = lines(before);
    let new = lines(after);
    let head = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let tail = old[head..]
        .iter()
        .rev()
        .zip(new[head..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let old = &old[head..old.len() - tail];
    let new = &new[head..new.len() - tail];
    let until = Instant::now() + Duration::from_millis(300);
    let mut found = Changes::default();
    for op in capture_diff_slices_deadline(Algorithm::Myers, old, new, Some(until)) {
        if op.tag() == DiffTag::Equal {
            continue;
        }
        found.removed += op.old_range().len();
        found.added += op.new_range().len();
        let range = op.new_range();
        found.places.push(head + range.start..head + range.end);
    }
    found
}

/// The changed places of `after` with line numbers and a little around them.
pub(super) fn snippet(after: &str, places: &[Range<usize>]) -> String {
    const AROUND: usize = 3;
    const MOST_LINES: usize = 60;
    const MOST_CHARS: usize = 8_000;
    let lines = lines(after);
    let mut out = String::new();
    let mut shown = 0;
    let mut next = 0;
    for (index, place) in places.iter().enumerate() {
        let from = place.start.saturating_sub(AROUND).max(next);
        let to = (place.end + AROUND).min(lines.len());
        if index > 0 && from > next && from < to {
            out.push_str("   ...\n");
        }
        for (at, line) in lines.iter().enumerate().take(to).skip(from) {
            if shown == MOST_LINES || out.len() > MOST_CHARS {
                out.push_str("   ... (more changed lines are not shown)\n");
                return out;
            }
            out.push_str(&numbered(at + 1, line));
            shown += 1;
        }
        next = next.max(to);
    }
    out
}

pub(super) fn size(bytes: u64) -> String {
    match bytes {
        1 => "1 byte".into(),
        0..=1023 => format!("{bytes} bytes"),
        1024..=1_048_575 => format!("{:.1} KB", bytes as f64 / 1024.0),
        1_048_576..=1_073_741_823 => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
        _ => format!("{:.1} GB", bytes as f64 / 1_073_741_824.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_encoding_comes_back_byte_for_byte() {
        let utf16 = |little: bool, mark: bool| {
            Encoding::Utf16 { little, bom: mark }
                .encode("Grüße, world\r\n")
                .unwrap()
        };
        let samples: Vec<Vec<u8>> = vec![
            b"plain\r\nmixed\n".to_vec(),
            b"\xEF\xBB\xBFwith mark\n".to_vec(),
            utf16(true, true),
            utf16(false, true),
            utf16(true, false),
            utf16(false, false),
            b"caf\xE9 \x81 legacy\n".to_vec(),
            Vec::new(),
        ];
        for bytes in samples {
            let decoded = decode(&bytes).unwrap();
            assert!(decoded.exact);
            assert_eq!(decoded.encoding.encode(&decoded.text).unwrap(), bytes);
        }
    }

    #[test]
    fn binary_is_not_text() {
        assert!(decode(b"\x7fELF\x02\x01\x01\0\0\0\0\0\x03").is_none());
        assert!(decode(b"a\0b").is_none());
        assert!(decode(&(0u8..=255).filter(|b| *b != 0).collect::<Vec<_>>()).is_none());
    }

    #[test]
    fn a_broken_utf16_file_is_readable_but_not_exact() {
        let decoded = decode(b"\xFF\xFEa\0\x00\xD8b\0").unwrap();
        assert!(!decoded.exact);
    }

    #[test]
    fn offsets_map_back_across_mixed_line_ends() {
        let original = "a\r\nb\nc\r\nd";
        let lf = Lf::new(original);
        assert_eq!(lf.text, "a\nb\nc\nd");
        assert_eq!(&original[lf.original(0)..lf.original(1)], "a");
        assert_eq!(&original[lf.original(1)..lf.original(2)], "\r\n");
        assert_eq!(&original[lf.original(4)..lf.original(7)], "c\r\nd");
        assert_eq!(lf.line_end(2..4), "\n");
        assert_eq!(lf.line_end(4..6), "\r\n");
    }

    #[test]
    fn changes_count_lines_and_point_at_them() {
        let found = changes("a\nb\nc\nd\n", "a\nB\nc\nd\ne\n");
        assert_eq!((found.added, found.removed), (2, 1));
        assert_eq!(found.places, vec![1..2, 4..5]);
    }
}

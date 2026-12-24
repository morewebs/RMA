//! What a command prints, turned into text an agent can use: decoded, without
//! terminal control codes, progress bars at their last state, and cut to a
//! budget that keeps the start and the end.

use std::collections::HashMap;
use std::fs::File;
use std::io::Write;
use std::time::Instant;

/// The most characters of one result.
const BUDGET: usize = 30_000;
/// How much of the budget the start gets. Errors tend to be at the end.
const HEAD: usize = 10_000;
/// A log stops growing here.
const LOG_LIMIT: u64 = 50 * 1024 * 1024;
/// A line longer than this is passed on in pieces.
const LONG_LINE: usize = 64 * 1024;

/// Turns the raw bytes of a command into clean text, whatever way the bytes
/// were split over reads.
#[derive(Clone, Default)]
pub(crate) struct Cleaner {
    pending: Vec<u8>,
    /// The last line was UTF-16.
    wide: bool,
    /// Part of the current line has already been passed on.
    partial: bool,
}

impl Cleaner {
    /// Text of the lines these bytes complete.
    pub fn feed(&mut self, bytes: &[u8]) -> String {
        self.pending.extend_from_slice(bytes);
        let mut out = String::new();
        let mut start = 0;
        let mut scan = 0;
        while let Some(found) = self.pending[scan..].iter().position(|b| *b == b'\n') {
            let end = scan + found;
            let line = &self.pending[start..end];
            // Two bytes of an Asian character can look like two letters. The
            // second byte of the newline settles it.
            let wide = is_wide(line, self.wide)
                || (self.wide && line.len() % 2 == 0 && self.pending.get(end + 1) == Some(&0));
            let mut next = end + 1;
            if wide {
                match self.pending.get(end + 1) {
                    // The other half of the newline has not arrived.
                    None if line.len() % 2 == 0 => break,
                    Some(0) if line.len() % 2 == 0 => next += 1,
                    // Half of some other character.
                    _ => {
                        scan = end + 1;
                        continue;
                    }
                }
            }
            let text = clean(&decode(line, wide));
            self.wide = wide;
            self.join(&mut out, &text);
            out.push('\n');
            self.partial = false;
            start = next;
            scan = next;
        }
        self.pending.drain(..start);
        if self.pending.len() > LONG_LINE {
            self.drop_redrawn();
            if self.pending.len() > LONG_LINE {
                out.push_str(&self.flush(false));
            }
        }
        out
    }

    /// The unfinished last line as it stands. Unless this is the end, a
    /// character or control code that is still arriving is kept back.
    pub fn flush(&mut self, end: bool) -> String {
        let wide = is_wide(&self.pending, self.wide);
        let whole = if end {
            self.pending.len()
        } else {
            whole_prefix(&self.pending, wide)
        };
        let line: Vec<u8> = self.pending.drain(..whole).collect();
        let text = clean(&decode(&line, wide));
        self.wide = wide;
        let mut out = String::new();
        self.join(&mut out, &text);
        self.partial |= !out.is_empty();
        out
    }

    /// What `flush` would pass on now. Empty while there is only the start of
    /// something, such as a carriage return whose newline may still come.
    fn peek(&self) -> String {
        if self.pending.is_empty() {
            return String::new();
        }
        self.clone().flush(false)
    }

    /// Adds a line's last state. A redraw of a line that was already passed
    /// on starts a new line, because the old state cannot be taken back.
    fn join(&self, out: &mut String, text: &str) {
        let line = text.trim_end_matches('\r');
        let state = line
            .rsplit('\r')
            .find(|part| !part.trim().is_empty())
            .unwrap_or_else(|| line.rsplit('\r').next().unwrap_or(""));
        if self.partial && line.contains('\r') && !state.is_empty() {
            out.push('\n');
        }
        out.push_str(state);
    }

    /// Forgets the states of a progress bar that were drawn over.
    fn drop_redrawn(&mut self) {
        if self.wide {
            return;
        }
        let end = self.pending.len().saturating_sub(1);
        if let Some(at) = self.pending[..end].iter().rposition(|b| *b == b'\r') {
            self.pending.drain(..at);
        }
    }
}

/// Whether a line is UTF-16 (little endian), which some Windows programs
/// write into a pipe without saying so.
fn is_wide(line: &[u8], before: bool) -> bool {
    if line.starts_with(&[0xff, 0xfe]) {
        return true;
    }
    if line.is_empty() {
        return before;
    }
    let zeros = line.iter().skip(1).step_by(2).filter(|b| **b == 0).count();
    if zeros > 0 && zeros * 4 >= line.len() {
        return true;
    }
    before
        && !line
            .iter()
            .all(|b| matches!(b, b'\t' | b'\r' | 0x1b | 0x20..=0x7e))
}

fn decode(bytes: &[u8], wide: bool) -> String {
    if wide {
        let bytes = bytes.strip_prefix(&[0xff, 0xfe]).unwrap_or(bytes);
        let units: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.to_owned();
    }
    // Mostly UTF-8 with a broken character stays UTF-8. Otherwise it is the
    // code page of this Windows.
    let (mut good, mut bad) = (0, 0);
    for chunk in bytes.utf8_chunks() {
        good += chunk.valid().chars().filter(|c| !c.is_ascii()).count();
        bad += usize::from(!chunk.invalid().is_empty());
    }
    if good < bad {
        if let Some(text) = from_code_page(bytes) {
            return text;
        }
    }
    String::from_utf8_lossy(bytes).into_owned()
}

#[cfg(not(windows))]
fn from_code_page(_: &[u8]) -> Option<String> {
    None
}

/// Text in the code page console programs use here.
#[cfg(windows)]
#[allow(unsafe_code)]
fn from_code_page(bytes: &[u8]) -> Option<String> {
    use windows_sys::Win32::Globalization::{CP_OEMCP, MultiByteToWideChar};
    let len = i32::try_from(bytes.len()).ok()?;
    let mut wide = vec![0u16; bytes.len() * 2];
    // SAFETY: both buffers outlive the call and their real sizes are passed.
    let count = unsafe {
        MultiByteToWideChar(
            CP_OEMCP,
            0,
            bytes.as_ptr(),
            len,
            wide.as_mut_ptr(),
            i32::try_from(wide.len()).ok()?,
        )
    };
    let count = usize::try_from(count).ok().filter(|count| *count > 0)?;
    Some(String::from_utf16_lossy(&wide[..count]))
}

/// How much of `bytes` can be decoded and cleaned without what comes next.
fn whole_prefix(bytes: &[u8], wide: bool) -> usize {
    if wide {
        return bytes.len() - bytes.len() % 2;
    }
    let mut end = bytes.len();
    if let Err(error) = std::str::from_utf8(bytes) {
        if error.error_len().is_none() {
            end = error.valid_up_to();
        }
    }
    // A lone carriage return may be half of a line ending.
    if bytes[..end].ends_with(b"\r") {
        end -= 1;
    }
    let recent = end.saturating_sub(256);
    if let Some(at) = bytes[recent..end].iter().rposition(|b| *b == 0x1b) {
        let at = recent + at;
        let text = String::from_utf8_lossy(&bytes[at + 1..end]);
        if escape_length(&text).is_none() {
            return at;
        }
    }
    end
}

/// The bytes a control sequence takes after its escape character, or `None`
/// while it is unfinished.
fn escape_length(rest: &str) -> Option<usize> {
    let mut chars = rest.char_indices();
    let (_, kind) = chars.next()?;
    match kind {
        '[' => chars
            .find(|(_, c)| ('\u{40}'..='\u{7e}').contains(c))
            .map(|(at, c)| at + c.len_utf8()),
        ']' | 'P' | 'X' | '^' | '_' => {
            let bell = rest.find('\u{7}').map(|at| at + 1);
            let string_end = rest.find("\u{1b}\\").map(|at| at + 2);
            match (bell, string_end) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            }
        }
        '(' | ')' | '*' | '+' | '#' | '%' | ' ' => chars.next().map(|(at, c)| at + c.len_utf8()),
        c => Some(c.len_utf8()),
    }
}

/// Removes control sequences and control characters, except tabs and carriage
/// returns, and applies backspaces.
fn clean(text: &str) -> String {
    if !text.bytes().any(|b| (b < 0x20 && b != b'\t') || b == 0x7f) {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        rest = &rest[c.len_utf8()..];
        match c {
            '\u{1b}' => rest = &rest[escape_length(rest).unwrap_or(0)..],
            '\u{8}' => {
                if !out.ends_with('\r') {
                    out.pop();
                }
            }
            '\t' | '\r' | '\n' => out.push(c),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// A stretch of output: all of it while it fits the budget, else its start
/// and its end.
#[derive(Clone, Default)]
struct Fresh {
    head: String,
    head_chars: usize,
    tail: String,
    tail_chars: usize,
    chars: usize,
    lines: usize,
}

impl Fresh {
    fn push(&mut self, text: &str) {
        let count = text.chars().count();
        self.chars += count;
        self.lines += text.bytes().filter(|b| *b == b'\n').count();
        let room = if self.tail.is_empty() {
            BUDGET - self.head_chars
        } else {
            0
        };
        let split = byte_at(text, room);
        self.head.push_str(&text[..split]);
        self.head_chars += count.min(room);
        self.tail.push_str(&text[split..]);
        self.tail_chars += count - count.min(room);
        if self.tail_chars > 3 * BUDGET {
            let cut = byte_at(&self.tail, self.tail_chars - BUDGET);
            self.tail.drain(..cut);
            self.tail_chars = BUDGET;
        }
    }

    fn is_empty(&self) -> bool {
        self.chars == 0
    }

    /// The text, and whether some was left out.
    fn render(&self, log: &str) -> (String, bool) {
        if self.chars <= BUDGET {
            return (self.head.clone(), false);
        }
        let head = first_lines(&self.head, HEAD);
        // Everything after the head is still here, or the tail alone is
        // longer than its share.
        let end = if self.tail_chars >= BUDGET - HEAD {
            self.tail.clone()
        } else {
            format!("{}{}", self.head, self.tail)
        };
        let tail = last_lines(&end, BUDGET - HEAD);
        let left = self.chars - head.chars().count() - tail.chars().count();
        let newlines = |text: &str| text.bytes().filter(|b| *b == b'\n').count();
        let lines = self.lines.saturating_sub(newlines(head) + newlines(tail));
        let text = format!(
            "{}\n\n[{} characters ({} lines) left out here. Full output: {log}]\n\n{tail}",
            head.trim_end_matches('\n'),
            grouped(left),
            grouped(lines),
        );
        (text, true)
    }
}

fn byte_at(text: &str, chars: usize) -> usize {
    text.char_indices()
        .nth(chars)
        .map_or(text.len(), |(at, _)| at)
}

/// Up to `chars` from the start, ending at a line end if one is near enough.
fn first_lines(text: &str, chars: usize) -> &str {
    let cut = &text[..byte_at(text, chars)];
    match cut.rfind('\n') {
        Some(at) if at >= cut.len() / 2 => &cut[..=at],
        _ => cut,
    }
}

/// Up to `chars` from the end, beginning at a line start if one is near.
fn last_lines(text: &str, chars: usize) -> &str {
    let total = text.chars().count();
    let from = byte_at(text, total.saturating_sub(chars));
    let cut = &text[from..];
    match cut.find('\n') {
        Some(at) if at < cut.len() / 2 => &cut[at + 1..],
        _ => cut,
    }
}

fn grouped(number: usize) -> String {
    let digits = number.to_string();
    let mut out = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at) % 3 == 0 {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// Takes a command's bytes: all clean text goes to its log, and each reader
/// is given what it has not had yet.
pub(crate) struct Sink {
    log: Option<File>,
    log_name: String,
    logged: u64,
    cleaner: Cleaner,
    /// Everything so far, for whoever has read nothing yet.
    whole: Fresh,
    /// What came since each reader last took its output.
    fresh: HashMap<String, Fresh>,
    last: Instant,
}

/// Output taken from a [`Sink`].
pub(crate) struct Taken {
    pub text: String,
    /// Some was left out, so the log is worth keeping.
    pub cut: bool,
}

impl Sink {
    pub fn new(log: File, log_name: String) -> Self {
        Self {
            log: Some(log),
            log_name,
            logged: 0,
            cleaner: Cleaner::default(),
            whole: Fresh::default(),
            fresh: HashMap::new(),
            last: Instant::now(),
        }
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        self.last = Instant::now();
        let text = self.cleaner.feed(bytes);
        self.add(&text);
    }

    /// Passes on an unfinished last line too.
    pub fn flush(&mut self, end: bool) {
        let text = self.cleaner.flush(end);
        self.add(&text);
    }

    /// Whether there is output this reader has not been given.
    pub fn has_new(&self, reader: &str) -> bool {
        let fresh = self.fresh.get(reader).unwrap_or(&self.whole);
        !fresh.is_empty() || !self.cleaner.peek().is_empty()
    }

    /// When the command last printed something.
    pub fn last_output(&self) -> Instant {
        self.last
    }

    /// The output since this reader's last time, within the budget. The first
    /// time that is all of it.
    pub fn take(&mut self, reader: &str) -> Taken {
        self.flush(false);
        let last = self.fresh.insert(reader.to_owned(), Fresh::default());
        let (text, cut) = last.as_ref().unwrap_or(&self.whole).render(&self.log_name);
        Taken {
            text: text.trim_end().to_owned(),
            cut,
        }
    }

    /// All output so far, within the budget. No reader misses anything by it.
    pub fn whole(&self) -> String {
        let mut whole = self.whole.clone();
        whole.push(&self.cleaner.peek());
        whole.render(&self.log_name).0.trim_end().to_owned()
    }

    fn add(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        self.whole.push(text);
        for fresh in self.fresh.values_mut() {
            fresh.push(text);
        }
        let Some(log) = &mut self.log else { return };
        let room = LOG_LIMIT.saturating_sub(self.logged);
        let fits = usize::try_from(room).map_or(true, |room| text.len() <= room);
        let written = if fits {
            log.write_all(text.as_bytes())
        } else {
            log.write_all(b"\n[This log stops here, at 50 MB.]\n")
        };
        self.logged += text.len() as u64;
        // A full disk must not stop the command.
        if !fits || written.is_err() {
            self.log = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(chunks: &[&[u8]]) -> String {
        let mut cleaner = Cleaner::default();
        let mut out = String::new();
        for chunk in chunks {
            out.push_str(&cleaner.feed(chunk));
        }
        out.push_str(&cleaner.flush(true));
        out
    }

    #[test]
    fn a_character_split_over_reads_survives() {
        let bytes = "naïve → 日本 🎉\n".as_bytes();
        for at in 0..bytes.len() {
            assert_eq!(all(&[&bytes[..at], &bytes[at..]]), "naïve → 日本 🎉\n");
        }
    }

    #[test]
    fn colours_and_titles_are_removed_even_when_split() {
        let bytes = b"\x1b]0;title\x07\x1b[1;31merror\x1b[0m: \x1b(Bbad\x1b[K\r\nnext";
        for at in 0..bytes.len() {
            assert_eq!(all(&[&bytes[..at], &bytes[at..]]), "error: bad\nnext");
        }
    }

    #[test]
    fn a_progress_bar_keeps_its_last_state() {
        assert_eq!(all(&[b"10%\r50%\r", b"100%\r\ndone\n"]), "100%\ndone\n");
        assert_eq!(all(&[b"10%\r50%\r        \r\n"]), "50%\n");
        assert_eq!(all(&[b"abc\x08\x08X\n"]), "aX\n");
    }

    #[test]
    fn a_line_shown_early_goes_on_where_it_stopped() {
        let mut cleaner = Cleaner::default();
        assert_eq!(cleaner.feed(b"Compiling"), "");
        assert_eq!(cleaner.flush(false), "Compiling");
        assert_eq!(cleaner.feed(b" done\n"), " done\n");
        cleaner.feed(b"10%");
        assert_eq!(cleaner.flush(false), "10%");
        assert_eq!(cleaner.feed(b"\r90%\r100%\n"), "\n100%\n");
        cleaner.feed("é".as_bytes()[..1].as_ref());
        assert_eq!(cleaner.flush(false), "");
        assert_eq!(cleaner.feed(&"é\n".as_bytes()[1..]), "é\n");
    }

    #[test]
    fn utf_16_is_decoded_next_to_utf_8() {
        let wide =
            |text: &str| -> Vec<u8> { text.encode_utf16().flat_map(u16::to_le_bytes).collect() };
        let mut bytes = b"before\n".to_vec();
        bytes.extend(wide("Distro: Übuntu\r\n\r\nsecond\r\n"));
        bytes.extend(b"after\n");
        for at in 0..bytes.len() {
            assert_eq!(
                all(&[&bytes[..at], &bytes[at..]]),
                "before\nDistro: Übuntu\n\nsecond\nafter\n"
            );
        }
        let mut marked = vec![0xff, 0xfe];
        marked.extend(wide("日本語\n終\n"));
        assert_eq!(all(&[&marked]), "日本語\n終\n");
    }

    #[test]
    fn an_endless_progress_bar_does_not_pile_up() {
        let mut cleaner = Cleaner::default();
        for step in 0..50_000 {
            assert_eq!(cleaner.feed(format!("\rstep {step}").as_bytes()), "");
        }
        assert!(cleaner.pending.len() <= LONG_LINE + 64);
        assert_eq!(cleaner.flush(true), "step 49999");
    }

    fn sink(dir: &tempfile::TempDir) -> Sink {
        let path = dir.path().join("a.log");
        Sink::new(File::create(&path).unwrap(), "a.log".into())
    }

    #[test]
    fn long_output_keeps_both_ends_on_whole_lines() {
        let dir = tempfile::tempdir().unwrap();
        for lines in [3_500, 4_200, 200_000] {
            let mut sink = sink(&dir);
            let mut full = String::new();
            for line in 0..lines {
                full.push_str(&format!("line {line:06}\n"));
            }
            for chunk in full.as_bytes().chunks(8_191) {
                sink.feed(chunk);
            }
            let taken = sink.take("a");
            assert!(taken.cut);
            assert!(taken.text.chars().count() < BUDGET + 200);
            assert!(taken.text.starts_with("line 000000\n"));
            assert!(taken.text.ends_with(&format!("line {:06}", lines - 1)));
            let shown: Vec<_> = taken
                .text
                .lines()
                .filter(|l| l.starts_with("line"))
                .collect();
            assert!(shown.iter().all(|line| line.len() == 11), "a line was cut");
            let left = grouped(lines - shown.len());
            assert!(
                taken
                    .text
                    .contains(&format!("({left} lines) left out here. Full output: a.log"))
            );
            assert_eq!(
                std::fs::read_to_string(dir.path().join("a.log")).unwrap(),
                full
            );
        }
    }

    #[test]
    fn output_is_given_once() {
        let dir = tempfile::tempdir().unwrap();
        let mut sink = sink(&dir);
        sink.feed(b"one\ntw");
        assert_eq!(sink.take("a").text, "one\ntw");
        assert!(!sink.has_new("a"));
        sink.feed(b"o\nthree\n");
        assert_eq!(sink.take("a").text, "o\nthree");
    }

    #[test]
    fn readers_do_not_take_output_from_each_other() {
        let dir = tempfile::tempdir().unwrap();
        let mut sink = sink(&dir);
        sink.feed(b"one\n10%");
        assert_eq!(sink.whole(), "one\n10%");
        sink.feed(b"\r20%\ntwo\n");
        // Looking at it did not break the progress line in two.
        assert_eq!(sink.take("a").text, "one\n20%\ntwo");
        assert!(sink.has_new("b") && !sink.has_new("a"));
        assert_eq!(sink.take("b").text, "one\n20%\ntwo");
        sink.feed(b"three\n");
        assert_eq!(sink.take("b").text, "three");
        assert_eq!(sink.take("a").text, "three");
        assert_eq!(sink.whole(), "one\n20%\ntwo\nthree");
    }

    #[test]
    fn the_start_of_something_is_not_news() {
        let dir = tempfile::tempdir().unwrap();
        let begun: [&[u8]; 3] = [b"10%\r", b"10%\x1b[3", b"10%\xe6\x97"];
        for bytes in begun {
            let mut sink = sink(&dir);
            sink.feed(bytes);
            assert!(sink.has_new("a"));
            assert_eq!(sink.take("a").text, "10%");
            assert!(!sink.has_new("a"), "{bytes:?}");
        }
    }

    #[test]
    fn a_log_stops_at_its_limit_and_the_end_is_still_shown() {
        let dir = tempfile::tempdir().unwrap();
        let mut sink = sink(&dir);
        let chunk = "0123456789abcde\n".repeat(65_536);
        for _ in 0..52 {
            sink.feed(chunk.as_bytes());
        }
        sink.feed(b"the end\n");
        assert!(sink.take("a").text.ends_with("the end"));
        let size = std::fs::metadata(dir.path().join("a.log")).unwrap().len();
        assert!(
            (LOG_LIMIT - 1_048_576..=LOG_LIMIT + 100).contains(&size),
            "{size}"
        );
    }

    #[cfg(windows)]
    #[test]
    fn text_in_the_console_code_page_is_readable() {
        // 0x81 is u-umlaut in both common western console code pages.
        let text = all(&[b"M\x81ller\n"]);
        assert!(!text.contains('\u{fffd}'), "{text}");
    }
}

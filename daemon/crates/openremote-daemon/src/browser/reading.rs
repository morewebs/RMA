//! What an agent has been read of a page and what is still to come: the
//! snapshot a cursor goes on through, and the console and network lines
//! taken from the browser that did not fit an answer. All of it is kept in
//! memory only, bounded, and gone with the tab.

use std::collections::{HashMap, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::{Duration, Instant};

/// Limit the model-facing page without changing the renderer's snapshot or
/// refs. Prefer complete lines; an exceptionally long line still advances.
pub const SNAPSHOT_PAGE_BYTES: usize = 8_000;
/// How long a snapshot can be read on after its last page.
const SNAPSHOT_KEPT: Duration = Duration::from_secs(5 * 60);
/// Snapshots kept at once, one for each chat and tab.
const SNAPSHOTS: usize = 32;

/// Lines kept for each chat, tab and kind until its agent reads them.
const LINES_KEPT: usize = 1_000;
const LINE_CHARS: usize = 2_000;
/// Chats and tabs whose lines are kept at once.
const QUEUES: usize = 64;

pub fn digest(parts: &[&str]) -> u64 {
    let mut hash = DefaultHasher::new();
    parts.hash(&mut hash);
    hash.finish()
}

/// An address without the place in the page it points at.
fn page_of(url: &str) -> &str {
    url.split('#').next().unwrap_or(url)
}

/// A long snapshot as it was when its first page was given.
#[derive(Clone, Debug)]
pub struct Kept {
    chat: String,
    tab: String,
    pub url: String,
    /// The one element it is of, if not the page.
    pub target: Option<String>,
    /// The browser's whole answer, to tell whether the page has changed.
    pub raw: u64,
    /// What the pages are cut from.
    pub text: String,
    revision: String,
    at: Instant,
}

impl Kept {
    pub fn new(
        chat: &str,
        tab: &str,
        url: &str,
        target: Option<String>,
        raw: &str,
        text: String,
    ) -> Self {
        Self {
            chat: chat.into(),
            tab: tab.into(),
            url: url.into(),
            target,
            raw: digest(&[raw]),
            revision: format!("{:016x}", digest(&[tab, url, &text])),
            text,
            at: Instant::now(),
        }
    }

    pub fn is_of(&self, url: &str) -> bool {
        page_of(&self.url) == page_of(url)
    }

    /// The page at `cursor` (the first without one) and the cursor after it.
    /// None: the cursor is of another snapshot.
    pub fn page(&self, cursor: Option<&str>) -> Option<(&str, Option<String>)> {
        let offset = match cursor {
            None => 0,
            Some(cursor) => {
                let (revision, at) = cursor.trim().split_once(':')?;
                if revision != self.revision {
                    return None;
                }
                at.parse::<usize>().ok()?
            }
        };
        let rest = self.text.get(offset..)?;
        if rest.len() <= SNAPSHOT_PAGE_BYTES {
            return Some((rest, None));
        }
        let mut end = SNAPSHOT_PAGE_BYTES;
        while !rest.is_char_boundary(end) {
            end -= 1;
        }
        if let Some(line_end) = rest[..end].rfind('\n') {
            end = line_end + 1;
        }
        let next = format!("{}:{}", self.revision, offset + end);
        Some((&rest[..end], Some(next)))
    }
}

/// The lines of a snapshot that hold `text`, each under the lines it sits
/// in, and how many there are. A match that names a box brings the box's
/// contents only where they match too.
pub fn find(snapshot: &str, text: &str) -> (String, usize) {
    let wanted = text.trim().to_lowercase();
    let depth = |line: &str| line.len() - line.trim_start_matches(' ').len();
    let mut above: Vec<(usize, &str, bool)> = Vec::new();
    let mut out = String::new();
    let mut found = 0;
    for line in snapshot.lines() {
        let at = depth(line);
        while above.last().is_some_and(|(depth, _, _)| *depth >= at) {
            above.pop();
        }
        let hit = line.to_lowercase().contains(&wanted);
        if hit {
            found += 1;
            for (_, parent, shown) in &mut above {
                if !*shown {
                    out.push_str(parent);
                    out.push('\n');
                    *shown = true;
                }
            }
            out.push_str(line);
            out.push('\n');
        }
        above.push((at, line, hit));
    }
    (out, found)
}

/// Which of a page's lines a read is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    /// Problems first, repeats and loaded files counted.
    Sorted,
    /// Only problems; the rest waits.
    Errors,
    /// Every line in the order it came.
    All,
}

struct Line {
    text: String,
    /// It was given as a part of a count, so it no longer counts as unread.
    counted: bool,
}

#[derive(Default)]
struct Queue {
    lines: VecDeque<Line>,
    /// Lines that were lost before anyone read them.
    lost: u64,
    used: Option<Instant>,
}

#[derive(Default)]
pub struct Reading {
    snapshots: Vec<Kept>,
    logs: HashMap<LogKey, Queue>,
}

/// Whose lines, of which tab, of which kind (`console` or `network`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LogKey {
    pub chat: String,
    pub tab: String,
    pub kind: String,
}

impl Reading {
    pub fn keep_snapshot(&mut self, kept: Kept) {
        self.snapshots.retain(|k| {
            (k.chat != kept.chat || k.tab != kept.tab) && k.at.elapsed() < SNAPSHOT_KEPT
        });
        if self.snapshots.len() >= SNAPSHOTS {
            self.snapshots.remove(0);
        }
        self.snapshots.push(kept);
    }

    /// The kept snapshot `cursor` goes on through, for as long again.
    pub fn snapshot(&mut self, chat: &str, tab: &str, cursor: &str) -> Option<Kept> {
        self.snapshots.retain(|k| k.at.elapsed() < SNAPSHOT_KEPT);
        let kept = self
            .snapshots
            .iter_mut()
            .find(|k| k.chat == chat && k.tab == tab && k.page(Some(cursor)).is_some())?;
        kept.at = Instant::now();
        Some(kept.clone())
    }

    /// The tab shows another page now: what was kept of the last is over.
    pub fn moved(&mut self, tab: &str, url: &str) {
        self.snapshots.retain(|k| k.tab != tab || k.is_of(url));
    }

    pub fn closed(&mut self, tab: &str) {
        self.snapshots.retain(|k| k.tab != tab);
        self.logs.retain(|key, _| key.tab != tab);
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Lines the browser handed over for `key`'s chat. The browser gives
    /// each line once, so every chat that reads this tab gets them too.
    pub fn take_in(&mut self, key: &LogKey, lines: &[&str], lost: u64) {
        if !self.logs.contains_key(key) {
            if self.logs.len() >= QUEUES {
                let oldest = self.logs.iter().min_by_key(|(_, q)| q.used);
                if let Some(oldest) = oldest.map(|(key, _)| key.clone()) {
                    self.logs.remove(&oldest);
                }
            }
            self.logs.insert(key.clone(), Queue::default());
        }
        for (_, queue) in self
            .logs
            .iter_mut()
            .filter(|(k, _)| k.tab == key.tab && k.kind == key.kind)
        {
            queue.lost += lost;
            for line in lines {
                queue.lines.push_back(Line {
                    text: line.chars().take(LINE_CHARS).collect(),
                    counted: false,
                });
            }
            while queue.lines.len() > LINES_KEPT {
                if queue.lines.pop_front().is_some_and(|line| !line.counted) {
                    queue.lost += 1;
                }
            }
        }
    }

    /// The next lines for `key`'s chat, about `max` bytes of them, and what
    /// to say beside them. What does not fit stays for the next read.
    pub fn read_logs(&mut self, key: &LogKey, filter: Filter, max: usize) -> LogPage {
        let Some(queue) = self.logs.get_mut(key) else {
            return LogPage::default();
        };
        queue.used = Some(Instant::now());
        let network = key.kind == "network";
        let mut page = LogPage {
            lost: std::mem::take(&mut queue.lost),
            ..LogPage::default()
        };
        // Lines in the order they are given, and which entries each covers.
        let mut groups: Vec<(String, Vec<usize>)> = Vec::new();
        let mut files = 0;
        if filter == Filter::All {
            groups.extend(
                queue
                    .lines
                    .iter()
                    .enumerate()
                    .map(|(at, line)| (line.text.clone(), vec![at])),
            );
        } else {
            let mut others: Vec<(String, Vec<usize>)> = Vec::new();
            let mut seen: HashMap<String, (bool, usize)> = HashMap::new();
            for (at, line) in queue.lines.iter_mut().enumerate() {
                if line.counted {
                    continue;
                }
                let problem = is_problem(&line.text, network);
                if !problem && filter == Filter::Errors {
                    continue;
                }
                if !problem && network && is_loaded_file(&line.text) {
                    line.counted = true;
                    files += 1;
                    continue;
                }
                let list = if problem { &mut groups } else { &mut others };
                match seen.get(&line.text) {
                    Some((_, place)) => list[*place].1.push(at),
                    None => {
                        seen.insert(line.text.clone(), (problem, list.len()));
                        list.push((line.text.clone(), vec![at]));
                    }
                }
            }
            groups.extend(others);
        }
        let mut given = Vec::new();
        for (text, places) in groups {
            let shown = match places.len() {
                1 => text,
                times => format!("{text} (x{times})"),
            };
            if !page.text.is_empty() && page.text.len() + shown.len() + 1 > max {
                break;
            }
            if !page.text.is_empty() {
                page.text.push('\n');
            }
            page.text.push_str(&shown);
            given.extend(places);
        }
        given.sort_unstable();
        for at in given.into_iter().rev() {
            queue.lines.remove(at);
        }
        page.files = files;
        page.remain = queue.lines.iter().filter(|line| !line.counted).count();
        page
    }
}

/// One answer's worth of a page's lines.
#[derive(Debug, Default)]
pub struct LogPage {
    pub text: String,
    /// Loaded files counted in place of being listed.
    pub files: usize,
    /// Unread lines still kept.
    pub remain: usize,
    /// Lines the page wrote that were never read.
    pub lost: u64,
}

impl LogPage {
    /// What the lines alone do not say.
    pub fn notes(&self, filter: Filter) -> Vec<String> {
        let mut notes = Vec::new();
        if self.files > 0 {
            notes.push(format!(
                "{} loaded pictures, styles, scripts and fonts are not listed; filter \"all\" lists them.",
                self.files
            ));
        }
        if self.remain > 0 {
            notes.push(match filter {
                Filter::Errors => format!(
                    "{} more lines are kept; without the filter they are listed.",
                    self.remain
                ),
                _ => format!("{} lines remain; call browser_logs again.", self.remain),
            });
        }
        if self.lost > 0 {
            notes.push(format!(
                "{} older lines were lost: the page wrote more than is kept.",
                self.lost
            ));
        }
        notes
    }
}

/// The browser's own words for a line: `[error] ...`, `GET 404 <url> (Fetch)`
/// or `GET failed <url> (Script): why` on a computer, `GET <url> -> 404` or
/// `GET <url> -> failed: why` on a phone.
fn is_problem(line: &str, network: bool) -> bool {
    if network {
        let after = line.rsplit_once(" -> ").map(|(_, end)| end);
        return [line.split_whitespace().nth(1), after]
            .into_iter()
            .flatten()
            .any(|end| {
                end.starts_with("failed") || end.parse::<u16>().is_ok_and(|status| status >= 400)
            });
    }
    ["[error]", "[warning]", "[warn]", "[assert]"]
        .iter()
        .any(|level| line.starts_with(level))
}

fn is_loaded_file(line: &str) -> bool {
    ["Image", "Stylesheet", "Script", "Font", "Media"]
        .iter()
        .any(|kind| line.ends_with(&format!("({kind})")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(chat: &str, tab: &str, text: &str) -> Kept {
        Kept::new(
            chat,
            tab,
            "https://a.test/list#top",
            None,
            text,
            text.into(),
        )
    }

    #[test]
    fn snapshot_pages_preserve_unicode_lines_and_make_progress() {
        let text = format!("{}{}", "é🦋\n".repeat(1_500), "🌍".repeat(3_000));
        let whole = kept("c", "1", &text);
        let mut cursor = None;
        let mut joined = String::new();
        loop {
            let (page, next) = whole.page(cursor.as_deref()).unwrap();
            assert!(page.len() <= SNAPSHOT_PAGE_BYTES && !page.is_empty());
            if cursor.is_none() {
                assert!(page.ends_with('\n'));
            }
            joined.push_str(page);
            let Some(next) = next else { break };
            assert!(kept("c", "2", &text).page(Some(&next)).is_none());
            assert!(kept("c", "1", "changed").page(Some(&next)).is_none());
            cursor = Some(next);
        }
        assert_eq!(joined, text);
        assert!(whole.page(Some("garbled")).is_none());
        assert!(
            whole
                .page(Some(&format!("{}:999999", whole.revision)))
                .is_none()
        );
    }

    #[test]
    fn a_snapshot_is_kept_for_its_own_chat_until_the_tab_moves_on() {
        let text = "- text: a line\n".repeat(2_000);
        let mut reading = Reading::default();
        let first = kept("c1", "1", &text);
        let cursor = first.page(None).unwrap().1.unwrap();
        reading.keep_snapshot(first);
        reading.keep_snapshot(kept("c2", "1", &text));
        assert!(reading.snapshot("c1", "1", &cursor).is_some());
        assert!(reading.snapshot("c1", "2", &cursor).is_none());
        assert!(reading.snapshot("c3", "1", &cursor).is_none());
        // Another place in the same page is the same page.
        reading.moved("1", "https://a.test/list#end");
        assert!(reading.snapshot("c1", "1", &cursor).is_some());
        reading.moved("1", "https://a.test/other");
        assert!(reading.snapshot("c1", "1", &cursor).is_none());
        for n in 0..SNAPSHOTS * 2 {
            reading.keep_snapshot(kept("c", &n.to_string(), &text));
        }
        assert_eq!(reading.snapshots.len(), SNAPSHOTS);
    }

    #[test]
    fn found_lines_come_under_the_lines_they_sit_in() {
        let page = "- main\n  - table \"Orders\"\n    - row\n      - cell \"Paid\" [ref=e1]\n    - row\n      - cell \"Late\" [ref=e2]\n- contentinfo\n  - link \"Paid plans\" [ref=e3]";
        let (text, found) = find(page, "paid");
        assert_eq!(found, 2);
        assert_eq!(
            text,
            "- main\n  - table \"Orders\"\n    - row\n      - cell \"Paid\" [ref=e1]\n- contentinfo\n  - link \"Paid plans\" [ref=e3]\n"
        );
        assert_eq!(find(page, "nothing"), (String::new(), 0));
    }

    fn key(chat: &str, kind: &str) -> LogKey {
        LogKey {
            chat: chat.into(),
            tab: "1".into(),
            kind: kind.into(),
        }
    }

    #[test]
    fn problems_come_first_and_what_does_not_fit_waits() {
        let mut reading = Reading::default();
        let console = key("c", "console");
        let mut lines: Vec<String> = (0..50).map(|n| format!("[log] step {n:02}")).collect();
        lines.push("[error] it broke".into());
        let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
        reading.take_in(&console, &lines, 0);
        let first = reading.read_logs(&console, Filter::Sorted, 200);
        assert!(first.text.starts_with("[error] it broke\n[log] step 00\n"));
        assert!(first.remain > 0);
        let mut read = first.text.clone();
        loop {
            let next = reading.read_logs(&console, Filter::Sorted, 200);
            if next.text.is_empty() {
                assert_eq!(next.remain, 0);
                break;
            }
            read.push('\n');
            read.push_str(&next.text);
        }
        let mut read: Vec<&str> = read.lines().collect();
        read.sort_unstable();
        let mut all = lines.clone();
        all.sort_unstable();
        assert_eq!(read, all, "every line is given once");
    }

    #[test]
    fn repeats_and_loaded_files_are_counted_and_all_still_lists_the_files() {
        let mut reading = Reading::default();
        let network = key("c", "network");
        let lines = [
            "GET 200 https://a.test/app.js (Script)",
            "GET 200 https://a.test/api (Fetch)",
            "GET 200 https://a.test/api (Fetch)",
            "GET failed https://a.test/x.png (Image): net::ERR",
            "GET 404 https://a.test/y.css (Stylesheet)",
        ];
        reading.take_in(&network, &lines, 3);
        let page = reading.read_logs(&network, Filter::Sorted, 16_000);
        assert_eq!(
            page.text,
            format!("{}\n{}\n{} (x2)", lines[3], lines[4], lines[1])
        );
        assert_eq!((page.files, page.remain, page.lost), (1, 0, 3));
        assert_eq!(page.notes(Filter::Sorted).len(), 2);
        let again = reading.read_logs(&network, Filter::Sorted, 16_000);
        assert!(again.text.is_empty() && again.notes(Filter::Sorted).is_empty());
        let all = reading.read_logs(&network, Filter::All, 16_000);
        assert_eq!(all.text, lines[0]);
    }

    #[test]
    fn a_phones_failed_requests_are_problems_too() {
        assert!(is_problem("GET https://a.test/x -> 404", true));
        assert!(is_problem(
            "GET https://a.test/x -> failed: timed out",
            true
        ));
        assert!(!is_problem("GET https://a.test/ (the page)", true));
        assert!(!is_problem("GET 304 https://a.test/failed (Fetch)", true));
        assert!(is_problem("[warning] old", false) && !is_problem("[info] ok", false));
    }

    #[test]
    fn asking_for_errors_leaves_the_rest_and_all_keeps_the_order() {
        let mut reading = Reading::default();
        let console = key("c", "console");
        reading.take_in(&console, &["[log] a", "[error] b", "[log] c"], 0);
        let errors = reading.read_logs(&console, Filter::Errors, 16_000);
        assert_eq!((errors.text.as_str(), errors.remain), ("[error] b", 2));
        reading.take_in(&console, &["[error] d"], 0);
        let all = reading.read_logs(&console, Filter::All, 16_000);
        assert_eq!(all.text, "[log] a\n[log] c\n[error] d");
    }

    #[test]
    fn two_chats_reading_one_tab_each_get_its_lines_and_a_closed_tab_keeps_none() {
        let mut reading = Reading::default();
        let (one, two) = (key("c1", "console"), key("c2", "console"));
        reading.take_in(&one, &["[log] a"], 0);
        reading.take_in(&two, &["[log] b"], 0);
        assert_eq!(
            reading.read_logs(&one, Filter::All, 16_000).text,
            "[log] a\n[log] b"
        );
        assert_eq!(reading.read_logs(&two, Filter::All, 16_000).text, "[log] b");
        let many = vec!["[log] n"; LINES_KEPT + 5];
        reading.take_in(&one, &many, 0);
        assert_eq!(reading.read_logs(&one, Filter::Sorted, 16_000).lost, 5);
        reading.closed("1");
        assert!(reading.logs.is_empty());
    }
}

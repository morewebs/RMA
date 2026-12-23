//! Glob and Grep, and the bounded folder walk under them.

use std::fs::{File, Metadata};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use globset::{GlobBuilder, GlobMatcher};
use grep_matcher::{LineTerminator, Matcher};
use grep_regex::{RegexMatcher, RegexMatcherBuilder};
use grep_searcher::{
    BinaryDetection, Searcher, SearcherBuilder, Sink, SinkContext, SinkFinish, SinkMatch,
};
use ignore::overrides::{Override, OverrideBuilder};
use ignore::types::{Types, TypesBuilder};
use ignore::{WalkBuilder, WalkState};
use serde_json::Value;

use super::disk::{Fence, Stop, real};
use super::text::cut;
use crate::args::Args;
use crate::paths::{resolve, show};

/// How long a search looks before it answers with what it has.
pub(super) const TIME: Duration = Duration::from_secs(20);
const MOST_GLOB: usize = 100;
const MOST_FOUND: usize = 50_000;
const MOST_CHARS: usize = 30_000;
const LINES: usize = 250;
const LINE_CHARS: usize = 500;
/// The most of one file that a search holds in memory.
const MOST_HELD: usize = 64 * 1024 * 1024;

/// A walk that ends when nobody waits, when time is up, or when it is done.
pub(crate) struct Walk {
    /// The folder as the agent named it.
    named: PathBuf,
    root: PathBuf,
    fence: Fence,
    stop: Stop,
    until: Instant,
    /// Globs whose excluded folders are not entered.
    globs: Option<Override>,
}

impl Walk {
    pub fn new(folder: &Path, fence: &Fence, stop: &Stop, until: Instant) -> Self {
        Self {
            named: folder.to_path_buf(),
            root: real(folder),
            fence: fence.clone(),
            stop: stop.clone(),
            until,
            globs: None,
        }
    }

    pub fn builder(&self, ignored_too: bool) -> WalkBuilder {
        let mut walk = WalkBuilder::new(&self.root);
        // Without a repository, only ignore files inside the folder count: one
        // further up was written for something else.
        let in_repo = self.root.ancestors().any(|dir| dir.join(".git").exists());
        walk.hidden(false)
            .require_git(false)
            .parents(in_repo)
            .threads(std::thread::available_parallelism().map_or(4, |n| n.get().min(8)));
        if ignored_too {
            walk.ignore(false)
                .git_ignore(false)
                .git_global(false)
                .git_exclude(false)
                .parents(false);
        }
        let fence = self
            .fence
            .matters_below(&self.root)
            .then(|| self.fence.clone());
        let globs = self.globs.clone();
        walk.filter_entry(move |entry| {
            if entry.depth() == 0 {
                return true;
            }
            if entry.file_name() == ".git" {
                return false;
            }
            // What is private or left out is a folder, with all that is in it.
            !entry.file_type().is_some_and(|kind| kind.is_dir())
                || !fence
                    .as_ref()
                    .is_some_and(|fence| fence.hides(entry.path()))
                    && !globs
                        .as_ref()
                        .is_some_and(|globs| globs.matched(entry.path(), true).is_ignore())
        });
        walk
    }

    pub fn over(&self) -> bool {
        self.stop.is_set() || Instant::now() > self.until
    }

    /// Calls `visit` for every file, from several threads, until it says
    /// false. True when the walk saw everything.
    fn files(&self, ignored_too: bool, visit: impl Fn(&Path) -> bool + Sync) -> bool {
        let whole = AtomicBool::new(true);
        self.builder(ignored_too).build_parallel().run(|| {
            Box::new(|entry| {
                if self.over() {
                    whole.store(false, Ordering::Relaxed);
                    return WalkState::Quit;
                }
                // A folder this account may not open is passed over.
                let Ok(entry) = entry else {
                    return WalkState::Continue;
                };
                if entry.file_type().is_some_and(|kind| kind.is_file()) && !visit(entry.path()) {
                    whole.store(false, Ordering::Relaxed);
                    return WalkState::Quit;
                }
                WalkState::Continue
            })
        });
        whole.into_inner()
    }

    /// Up to `most` files that `fits`, ignoring what git ignores.
    pub fn first(&self, most: usize, fits: impl Fn(&Path) -> bool + Sync) -> Vec<PathBuf> {
        if most == 0 {
            return Vec::new();
        }
        let found = Mutex::new(Vec::new());
        self.files(false, |path| {
            if !fits(path) {
                return true;
            }
            let mut found = held(&found);
            if found.len() < most {
                found.push(self.name(path));
            }
            found.len() < most
        });
        let mut found = found.into_inner().unwrap_or_else(PoisonError::into_inner);
        found.sort();
        found
    }

    /// A found path under the name the agent gave the folder.
    fn name(&self, path: &Path) -> PathBuf {
        match path.strip_prefix(&self.root) {
            Ok(rest) if rest.as_os_str().is_empty() => self.named.clone(),
            Ok(rest) => self.named.join(rest),
            Err(_) => path.to_path_buf(),
        }
    }
}

fn held<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How found paths are written: relative to the start folder when the agent
/// asked in relative terms, else whole.
#[derive(Clone)]
pub(super) struct Naming(Option<PathBuf>);

impl Naming {
    fn new(asked: Option<&str>, start_in: &Path) -> Self {
        let relative = asked.is_none_or(|raw| {
            let raw = raw.trim();
            !raw.starts_with(['~', '/', '\\'])
                && !raw.contains(':')
                && !Path::new(raw).is_absolute()
        });
        Self(relative.then(|| start_in.to_path_buf()))
    }

    fn text(&self, path: &Path) -> String {
        let short = self
            .0
            .as_ref()
            .and_then(|start| path.strip_prefix(start).ok());
        show(short.unwrap_or(path))
    }
}

fn modified(meta: Option<Metadata>) -> SystemTime {
    meta.and_then(|meta| meta.modified().ok())
        .unwrap_or(SystemTime::UNIX_EPOCH)
}

// Glob

#[derive(Clone)]
pub(super) struct Glob {
    pattern: String,
    pub folder: PathBuf,
    matcher: GlobMatcher,
    /// A pattern without a slash fits a name at any depth.
    name_only: bool,
    naming: Naming,
}

#[derive(Default)]
pub(super) struct GlobFound {
    files: Vec<(SystemTime, PathBuf)>,
    ignored: Vec<PathBuf>,
    whole: bool,
}

/// Where a pattern begins: its leading parts without wildcards, and the rest.
fn split_pattern(pattern: &str) -> (&str, &str) {
    let wild = pattern.find(['*', '?', '[', '{']).unwrap_or(pattern.len());
    match pattern[..wild].rfind('/') {
        Some(0) => ("/", &pattern[1..]),
        Some(at) => (&pattern[..at], &pattern[at + 1..]),
        None => ("", pattern),
    }
}

impl Glob {
    pub fn new(args: &Value, start_in: &Path) -> Result<Self, String> {
        let args = Args::new(args);
        let mut pattern = args
            .need_text(&["pattern", "glob", "glob_pattern"])?
            .trim()
            .to_string();
        if cfg!(windows) {
            pattern = pattern.replace('\\', "/");
        }
        if pattern.is_empty() {
            return Err("`pattern` is empty. Give one such as **/*.rs.".into());
        }
        let asked = args.text(PLACE).filter(|path| !path.trim().is_empty());
        let mut folder = match &asked {
            Some(path) => resolve(path, start_in)?,
            None => start_in.to_path_buf(),
        };
        let (lead, rest) = split_pattern(&pattern);
        let name_only = !pattern.contains('/');
        let naming = Naming::new(
            asked.as_deref().or((!lead.is_empty()).then_some(lead)),
            start_in,
        );
        if !lead.is_empty() {
            // `C:` alone would be ambiguous, but as a lead it is the drive.
            folder = resolve(lead, &folder)?;
        }
        let rest = if rest.is_empty() { "*" } else { rest };
        let matcher = GlobBuilder::new(rest)
            .literal_separator(true)
            .case_insensitive(cfg!(any(windows, target_os = "macos")))
            .build()
            .map_err(|error| format!("The pattern is not valid: {error}."))?
            .compile_matcher();
        Ok(Self {
            pattern,
            folder,
            matcher,
            name_only,
            naming,
        })
    }

    fn fits(&self, root: &Path, path: &Path) -> bool {
        if self.name_only {
            return path
                .file_name()
                .is_some_and(|name| self.matcher.is_match(name));
        }
        path.strip_prefix(root)
            .is_ok_and(|path| self.matcher.is_match(path))
    }

    /// Looks for files, leaving what it has in `found` as it goes.
    pub fn run(&self, fence: &Fence, stop: &Stop, found: &Mutex<GlobFound>) {
        let walk = Walk::new(&self.folder, fence, stop, Instant::now() + TIME);
        let whole = walk.files(false, |path| {
            if !self.fits(&walk.root, path) {
                return true;
            }
            let row = (modified(std::fs::metadata(path).ok()), walk.name(path));
            let mut found = held(found);
            found.files.push(row);
            found.files.len() < MOST_FOUND
        });
        let none = held(found).files.is_empty();
        if whole && none {
            let again = Walk::new(
                &self.folder,
                fence,
                stop,
                Instant::now() + Duration::from_secs(3),
            );
            again.files(true, |path| {
                if !self.fits(&again.root, path) {
                    return true;
                }
                let mut found = held(found);
                found.ignored.push(again.name(path));
                found.ignored.len() < 5
            });
        }
        held(found).whole = whole;
    }

    pub fn answer(&self, found: &Mutex<GlobFound>) -> String {
        let mut found = held(found);
        let mut files = std::mem::take(&mut found.files);
        let mut out = String::new();
        if files.is_empty() {
            out.push_str(&format!(
                "No files found for {} in {}.\n",
                self.pattern,
                show(&self.folder)
            ));
            if !found.ignored.is_empty() {
                out.push_str("Files that git ignores do match, such as:\n");
                let mut ignored = std::mem::take(&mut found.ignored);
                ignored.sort();
                for path in ignored {
                    out.push_str(&format!("{}\n", self.naming.text(&path)));
                }
            }
            let (_, rest) = split_pattern(&self.pattern);
            if self.folder.join(rest).is_dir() {
                out.push_str(&format!(
                    "{0} is a folder: use {0}/** for the files in it.\n",
                    self.pattern
                ));
            }
        }
        files.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        for (_, path) in files.iter().take(MOST_GLOB) {
            out.push_str(&format!("{}\n", self.naming.text(path)));
        }
        if files.len() > MOST_GLOB {
            out.push_str(&format!(
                "(The {MOST_GLOB} newest of {} files. Use a narrower pattern or path to see others.)\n",
                files.len()
            ));
        }
        if !found.whole {
            out.push_str(&cut_short(&self.folder));
        }
        out
    }
}

fn cut_short(folder: &Path) -> String {
    format!(
        "(The search of {} was stopped before it was done, so there may be more. Give a `path` further in.)\n",
        show(folder)
    )
}

pub(super) const PLACE: &[&str] = &["path", "file_path", "folder", "directory", "dir", "cwd"];

// Grep

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Files,
    Content,
    Count,
}

#[derive(Clone)]
pub(super) struct Grep {
    pub path: PathBuf,
    matcher: RegexMatcher,
    mode: Mode,
    numbers: bool,
    before: usize,
    after: usize,
    multiline: bool,
    /// The pattern asks for line ends and nothing else, so a CRLF is not an LF.
    line_ends: bool,
    limit: usize,
    types: Option<Types>,
    globs: Vec<String>,
    naming: Naming,
}

struct Row {
    number: Option<u64>,
    text: String,
    hit: bool,
    /// The first line after a gap.
    apart: bool,
}

struct FileFound {
    path: PathBuf,
    modified: SystemTime,
    hits: u64,
    rows: Vec<Row>,
}

#[derive(Default)]
pub(super) struct GrepFound {
    files: Vec<FileFound>,
    rows: usize,
    searched: usize,
    binary: usize,
    /// Kept online by a sync service: reading would download them.
    online: usize,
    whole: bool,
}

impl Grep {
    pub fn new(args: &Value, start_in: &Path) -> Result<Self, String> {
        let args = Args::new(args);
        let pattern = args.need_text(&["pattern", "regex", "query"])?;
        if pattern.is_empty() {
            return Err("`pattern` is empty. Give a regular expression to look for.".into());
        }
        let asked = args.text(PLACE).filter(|path| !path.trim().is_empty());
        let path = match &asked {
            Some(path) => resolve(path, start_in)?,
            None => start_in.to_path_buf(),
        };
        let mode = match args.text(&["output_mode"]).as_deref().map(str::trim) {
            None | Some("" | "files_with_matches") => Mode::Files,
            Some("content") => Mode::Content,
            Some("count") => Mode::Count,
            Some(other) => {
                return Err(format!(
                    "`output_mode` is files_with_matches, content or count, not {other}."
                ));
            }
        };
        let number = |names: &[&str]| -> Result<Option<usize>, String> {
            Ok(args
                .number(names)?
                .map(|n| usize::try_from(n).unwrap_or(usize::MAX)))
        };
        let around = number(&["-C", "context", "C"])?;
        let asked_multiline = args.flag(&["multiline", "-U"])?.unwrap_or(false);
        // A pattern that spells out a line break can only mean this.
        let multiline = asked_multiline || pattern.contains('\n') || pattern.contains(r"\n");
        let line_ends = only_line_ends(&pattern);
        let pattern = if multiline && !line_ends {
            plain_breaks(&pattern)
        } else {
            pattern
        };
        let matcher = RegexMatcherBuilder::new()
            .case_insensitive(args.flag(&["-i", "i", "ignore_case", "case_insensitive"])?.unwrap_or(false))
            .multi_line(true)
            .dot_matches_new_line(asked_multiline)
            .crlf(!multiline)
            .build(&pattern)
            .map_err(|error| {
                format!(
                    "The pattern is not a valid regular expression: {error}\nTo find this exact text, use: {}",
                    regex::escape(&pattern)
                )
            })?;
        let types = match args.text(&["type"]).map(|name| name.trim().to_string()) {
            Some(name) if !name.is_empty() => Some(file_type(&name)?),
            _ => None,
        };
        let limit = match number(&["head_limit", "limit"])? {
            None => LINES,
            Some(0) => usize::MAX,
            Some(limit) => limit,
        };
        Ok(Self {
            path,
            matcher,
            mode,
            numbers: args.flag(&["-n", "n", "line_numbers"])?.unwrap_or(true),
            before: number(&["-B", "B"])?.or(around).unwrap_or(0).min(1_000),
            after: number(&["-A", "A"])?.or(around).unwrap_or(0).min(1_000),
            multiline,
            line_ends,
            limit,
            types,
            globs: args
                .text(&["glob", "include"])
                .map(|text| split_globs(&text))
                .unwrap_or_default(),
            naming: Naming::new(asked.as_deref(), start_in),
        })
    }

    fn overrides(&self, root: &Path) -> Result<Option<Override>, String> {
        if self.globs.is_empty() {
            return Ok(None);
        }
        let mut build = OverrideBuilder::new(root);
        for glob in &self.globs {
            build
                .add(glob)
                .map_err(|error| format!("`glob` is not valid: {error}."))?;
        }
        build
            .build()
            .map(Some)
            .map_err(|error| format!("`glob` is not valid: {error}."))
    }

    fn searcher(&self) -> Searcher {
        let mut build = SearcherBuilder::new();
        build
            .binary_detection(BinaryDetection::quit(0))
            .line_number(true)
            .multi_line(self.multiline)
            .heap_limit(Some(MOST_HELD));
        if !self.multiline {
            build.line_terminator(LineTerminator::crlf());
        }
        if self.mode == Mode::Content {
            build.before_context(self.before).after_context(self.after);
        }
        build.build()
    }

    /// Searches, leaving what it has in `found` as it goes.
    pub fn run(&self, fence: &Fence, stop: &Stop, found: &Mutex<GrepFound>) -> Result<(), String> {
        let mut walk = Walk::new(&self.path, fence, stop, Instant::now() + TIME);
        if walk.root.is_file() {
            self.search(&walk, &walk.root, found);
            held(found).whole = !walk.over();
            return Ok(());
        }
        walk.globs = self.overrides(&walk.root)?;
        // Every line past the limit is only counted, so a flood can end early.
        let most = self.limit.min(MOST_FOUND);
        let whole = walk.files(false, |path| {
            let wanted = walk
                .globs
                .as_ref()
                .is_none_or(|globs| !globs.matched(path, false).is_ignore())
                && self
                    .types
                    .as_ref()
                    .is_none_or(|types| !types.matched(path, false).is_ignore());
            if wanted {
                self.search(&walk, path, found);
            }
            let found = held(found);
            found.rows <= most.saturating_add(MOST_FOUND) && found.files.len() < MOST_FOUND
        });
        let mut found = held(found);
        found.whole = whole && !walk.over();
        Ok(())
    }

    fn search(&self, walk: &Walk, path: &Path, found: &Mutex<GrepFound>) {
        let Ok(file) = File::open(path) else { return };
        let meta = file.metadata().ok();
        if meta.as_ref().is_some_and(kept_online) {
            held(found).online += 1;
            return;
        }
        let mut sink = Collect {
            grep: self,
            rows: Vec::new(),
            hits: 0,
            apart: false,
            binary: false,
        };
        // An error part way, such as the time limit, keeps what was found.
        let mut searcher = self.searcher();
        let file = Watched { file, walk };
        let _ = if self.multiline {
            whole_text(file, self.line_ends)
                .and_then(|text| searcher.search_slice(&self.matcher, &text, &mut sink))
        } else {
            searcher.search_reader(&self.matcher, file, &mut sink)
        };
        let mut found = held(found);
        found.searched += 1;
        if sink.binary {
            found.binary += 1;
            return;
        }
        if sink.hits > 0 {
            found.rows += sink.rows.len();
            found.files.push(FileFound {
                path: walk.name(path),
                modified: modified(meta),
                hits: sink.hits,
                rows: sink.rows,
            });
        }
    }

    pub fn answer(&self, found: &Mutex<GrepFound>) -> String {
        let mut found = held(found);
        let mut files = std::mem::take(&mut found.files);
        let mut out = Capped::default();
        if files.is_empty() {
            out.text.push_str("No matches found\n");
        }
        match self.mode {
            Mode::Files => {
                files.sort_by(|a, b| {
                    b.modified
                        .cmp(&a.modified)
                        .then_with(|| a.path.cmp(&b.path))
                });
                if !files.is_empty() {
                    let s = if files.len() == 1 { "" } else { "s" };
                    out.text
                        .push_str(&format!("Found {} file{s}\n", files.len()));
                }
                for file in files.iter().take(self.limit) {
                    out.line(&self.naming.text(&file.path));
                }
                out.note(files.len(), "files");
            }
            Mode::Count => {
                files.sort_by(|a, b| a.path.cmp(&b.path));
                for file in files.iter().take(self.limit) {
                    out.line(&format!("{}:{}", self.naming.text(&file.path), file.hits));
                }
                out.note(files.len(), "files");
                if !files.is_empty() {
                    let hits: u64 = files.iter().map(|file| file.hits).sum();
                    out.text.push_str(&format!(
                        "\n{hits} matching lines in {} files\n",
                        files.len()
                    ));
                }
            }
            Mode::Content => {
                files.sort_by(|a, b| a.path.cmp(&b.path));
                self.content(&files, &mut out);
                out.note(files.iter().map(|file| file.rows.len()).sum(), "lines");
            }
        }
        let mut out = out.text;
        if files.is_empty() && found.whole {
            if found.searched == 0 && found.online == 0 {
                out.push_str("(No file here fits `path`, `glob` and `type`, so nothing was searched. Files that git ignores are left out.)\n");
            } else if found.binary > 0 && found.binary == found.searched {
                out.push_str("(What was searched is binary, not text.)\n");
            }
        }
        if found.online > 0 {
            out.push_str(&format!(
                "({} files that are kept online only were not searched.)\n",
                found.online
            ));
        }
        if !found.whole {
            out.push_str(&cut_short(&self.path));
        }
        out
    }

    fn content(&self, files: &[FileFound], out: &mut Capped) {
        // One named file needs no name on every line.
        let single = files.len() == 1 && files[0].path == self.path;
        let gaps = self.before + self.after > 0;
        for (index, file) in files.iter().enumerate() {
            let name = self.naming.text(&file.path);
            for (at, row) in file.rows.iter().enumerate() {
                if out.lines >= self.limit || out.full {
                    return;
                }
                if gaps && (row.apart || at == 0 && index > 0) {
                    out.text.push_str("--\n");
                }
                let mark = if row.hit { ':' } else { '-' };
                let mut line = String::new();
                if !single {
                    line.push_str(&format!("{name}{mark}"));
                }
                if let (true, Some(number)) = (self.numbers, row.number) {
                    line.push_str(&format!("{number}{mark}"));
                }
                line.push_str(&row.text);
                out.line(&line);
            }
        }
    }
}

/// Output that stops growing at the budget.
#[derive(Default)]
struct Capped {
    text: String,
    lines: usize,
    full: bool,
}

impl Capped {
    fn line(&mut self, line: &str) {
        if self.full || self.text.len() + line.len() > MOST_CHARS && self.lines > 0 {
            self.full = true;
            return;
        }
        self.text.push_str(line);
        self.text.push('\n');
        self.lines += 1;
    }

    fn note(&mut self, all: usize, what: &str) {
        if self.lines < all {
            self.text.push_str(&format!(
                "(The first {} of {all} {what}. Narrow the pattern, path or glob to see the rest.)\n",
                self.lines
            ));
        }
    }
}

struct Collect<'a> {
    grep: &'a Grep,
    rows: Vec<Row>,
    hits: u64,
    apart: bool,
    binary: bool,
}

impl Collect<'_> {
    fn add(&mut self, bytes: &[u8], mut number: Option<u64>, hit: bool) {
        for line in bytes.split_inclusive(|b| *b == b'\n') {
            let line = line.strip_suffix(b"\n").unwrap_or(line);
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            let apart = std::mem::take(&mut self.apart);
            // Far past any limit, lines matter only as a number.
            let text = if self.rows.len() < 20_000 {
                self.shorten(line, hit)
            } else {
                String::new()
            };
            self.rows.push(Row {
                number,
                text,
                hit,
                apart,
            });
            number = number.map(|n| n + 1);
        }
    }

    /// A long line around its first match.
    fn shorten(&self, line: &[u8], hit: bool) -> String {
        if line.len() <= LINE_CHARS {
            return String::from_utf8_lossy(line).into_owned();
        }
        let at = match self.grep.matcher.find(line) {
            Ok(Some(found)) if hit => found.start(),
            _ => 0,
        };
        let from = if at > LINE_CHARS - 100 { at - 100 } else { 0 };
        let part = &line[from..line.len().min(from + LINE_CHARS * 4)];
        let part = String::from_utf8_lossy(part);
        let (shown, _) = cut(&part, LINE_CHARS);
        let lead = if from > 0 { "..." } else { "" };
        let end = if from + shown.len() < line.len() {
            "..."
        } else {
            ""
        };
        format!("{lead}{shown}{end} [line cut: {} bytes in all]", line.len())
    }
}

impl Sink for Collect<'_> {
    type Error = io::Error;

    fn matched(&mut self, _: &Searcher, found: &SinkMatch<'_>) -> io::Result<bool> {
        self.hits += found.lines().count() as u64;
        match self.grep.mode {
            Mode::Files => return Ok(false),
            Mode::Count => {}
            Mode::Content => self.add(found.bytes(), found.line_number(), true),
        }
        Ok(self.rows.len() < MOST_FOUND)
    }

    fn context(&mut self, _: &Searcher, found: &SinkContext<'_>) -> io::Result<bool> {
        self.add(found.bytes(), found.line_number(), false);
        Ok(true)
    }

    fn context_break(&mut self, _: &Searcher) -> io::Result<bool> {
        self.apart = true;
        Ok(true)
    }

    fn binary_data(&mut self, _: &Searcher, _: u64) -> io::Result<bool> {
        self.binary = true;
        Ok(false)
    }

    fn finish(&mut self, _: &Searcher, end: &SinkFinish) -> io::Result<()> {
        self.binary |= end.binary_byte_offset().is_some();
        Ok(())
    }
}

/// A file that stops giving data when the search is over.
struct Watched<'a> {
    file: File,
    walk: &'a Walk,
}

impl Read for Watched<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.walk.over() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        self.file.read(buffer)
    }
}

/// A file for a pattern that spans lines, with plain line ends as Read shows
/// them, or with its own.
fn whole_text(file: Watched, own_ends: bool) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.take(MOST_HELD as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > MOST_HELD {
        return Err(io::ErrorKind::OutOfMemory.into());
    }
    if let Some((encoding, _)) = encoding_rs::Encoding::for_bom(&bytes) {
        if encoding != encoding_rs::UTF_8 {
            let (text, _) = encoding.decode_with_bom_removal(&bytes);
            return Ok(if own_ends {
                text.into_owned().into_bytes()
            } else {
                text.replace("\r\n", "\n").into_bytes()
            });
        }
    }
    if own_ends {
        return Ok(bytes);
    }
    let mut at = 0;
    for from in 0..bytes.len() {
        if bytes[from] != b'\r' || bytes.get(from + 1) != Some(&b'\n') {
            bytes[at] = bytes[from];
            at += 1;
        }
    }
    bytes.truncate(at);
    Ok(bytes)
}

/// Whether a pattern is made of line breaks alone, such as `\r\n`.
fn only_line_ends(pattern: &str) -> bool {
    let rest = pattern.replace(r"\r", "").replace(r"\n", "");
    rest.chars().all(|c| matches!(c, '\r' | '\n' | '?'))
}

/// A pattern in which a CR right before an LF is left out, as it is in the
/// text it is used on.
fn plain_breaks(pattern: &str) -> String {
    let mut parts = Vec::new();
    let mut rest = pattern;
    while let Some(first) = rest.chars().next() {
        // A backslash belongs to what follows it.
        let more = match first {
            '\\' => rest[1..].chars().next().map_or(0, char::len_utf8),
            _ => 0,
        };
        let (part, after) = rest.split_at(first.len_utf8() + more);
        if matches!(part, "\n" | r"\n") && matches!(parts.last(), Some(&("\r" | r"\r"))) {
            parts.pop();
        }
        parts.push(part);
        rest = after;
    }
    parts.concat()
}

#[cfg(windows)]
fn kept_online(meta: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    // FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS and RECALL_ON_OPEN.
    meta.file_attributes() & 0x0044_0000 != 0
}

#[cfg(not(windows))]
fn kept_online(_: &Metadata) -> bool {
    false
}

fn file_type(name: &str) -> Result<Types, String> {
    let name = name.trim_start_matches('.').to_ascii_lowercase();
    let mut build = TypesBuilder::new();
    build.add_defaults();
    if !build.definitions().iter().any(|known| known.name() == name) {
        // Not a name ripgrep has, so it is taken for a file extension.
        build
            .add(&name, &format!("*.{name}"))
            .map_err(|_| format!("`type` {name} is not a kind of file. Use `glob` instead."))?;
    }
    build.select(&name);
    build
        .build()
        .map_err(|error| format!("`type` is not valid: {error}."))
}

/// Several globs may come in one text, apart by spaces or commas that are not
/// inside braces.
fn split_globs(text: &str) -> Vec<String> {
    let mut globs = vec![String::new()];
    let mut depth = 0;
    for c in text.chars() {
        match c {
            '{' => depth += 1,
            '}' => depth -= 1,
            _ => {}
        }
        if depth <= 0 && (c == ',' || c.is_whitespace()) {
            globs.push(String::new());
        } else if let Some(last) = globs.last_mut() {
            last.push(if cfg!(windows) && c == '\\' { '/' } else { c });
        }
    }
    globs.retain(|glob| !glob.is_empty());
    globs
}

pub(super) type Shared<T> = Arc<Mutex<T>>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_break_in_a_pattern_has_one_spelling() {
        for (given, wanted) in [
            (r"a\r\nb", r"a\nb"),
            ("a\r\nb", "a\nb"),
            (r"a\r?\nb", r"a\r?\nb"),
            (r"[^\r\n]é\n", r"[^\n]é\n"),
            // A backslash and an r, not a CR.
            (r"\\r\n", r"\\r\n"),
            (r"end\", r"end\"),
        ] {
            assert_eq!(plain_breaks(given), wanted);
        }
        for pattern in [r"\r\n", "\r\n", r"\r?\n", r"\n\n"] {
            assert!(only_line_ends(pattern), "{pattern:?}");
        }
        for pattern in [r"a\r\n", r"\\r\n", r"\s\n", r"[^\r]\n"] {
            assert!(!only_line_ends(pattern), "{pattern:?}");
        }
    }
}

//! What a worker changed, for its lead to read. A diff that fits is given
//! whole. A longer one opens with every changed file and its counts, then
//! gives whole files a page at a time; one file or folder can be asked for.

use std::path::{Component, Path};

use serde::{Deserialize, Serialize};

use super::{diff_against, run_git_str};

/// The most one answer gives, in characters.
const LIMIT: usize = 12_000;
/// The most the list of changed files takes of it, and its first page.
const LIST: usize = 3_000;
const FIRST_AT_LEAST: usize = 4_000;
/// Room for the lines around a page.
const AROUND: usize = 1_400;
const COMMITS: usize = 20;
const STATUS: usize = 40;
const NAMES: usize = 600;

/// What to give of a worker's changes.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DiffAsk {
    /// The changed files and their counts only.
    pub stat: bool,
    /// Only this file, or what is under this folder.
    pub path: Option<String>,
    /// Which page of an answer that takes several, from 1.
    pub page: Option<usize>,
}

/// Whose changes, and against what.
pub(super) struct Changes<'a> {
    pub title: &'a str,
    /// The folder they are read in.
    pub ws: &'a Path,
    pub branch: Option<&'a str>,
    pub base: Option<&'a str>,
    /// For a worker in a folder it shares: the files its own edit calls name.
    pub edited: Option<Vec<String>>,
}

pub(super) async fn render(of: &Changes<'_>, ask: &DiffAsk) -> Result<String, String> {
    let (title, ws) = (of.title, of.ws);
    if !ws.is_dir() {
        return Err(format!(
            "Workspace {} for \"{title}\" no longer exists on disk.",
            ws.display()
        ));
    }
    if crate::git_place::place(ws).is_none() {
        return Err(format!(
            "Workspace {} for \"{title}\" is not a git repository, so there is no diff.{}",
            ws.display(),
            edited_line(of.edited.as_deref())
        ));
    }
    let paths = match ask.path.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
        Some(path) => pathspecs(ws, path)?,
        None => Vec::new(),
    };
    let mut head = match of.branch {
        Some(branch) => format!("Worker \"{title}\" on branch {branch} ({}):", ws.display()),
        None => format!("Worker \"{title}\" ({}):", ws.display()),
    };
    if of.edited.is_some() {
        head.push_str(&format!(
            "\nIt shares this folder, so this is everything uncommitted here, whoever changed it. What was committed is not shown.{}",
            edited_line(of.edited.as_deref())
        ));
    }
    let mut args = vec!["status", "--short", "--"];
    args.extend(paths.iter().map(String::as_str));
    let status = run_git_str(ws, &args).await?;
    let status = status.trim_end();
    let commits = match of.base {
        Some(base) => run_git_str(ws, &["log", "--oneline", &format!("{base}..HEAD")])
            .await
            .unwrap_or_default(),
        None => String::new(),
    };
    let commits = commits.trim_end();
    if !commits.is_empty() {
        head.push_str(&format!(
            "\n\nCommits:\n{}",
            first_lines(commits, COMMITS, 100)
        ));
    }
    let base = of.base.unwrap_or("HEAD");
    let options: &[&str] = if ask.stat {
        &["--stat=400", "--stat-graph-width=10", "--no-color"]
    } else {
        &[
            "--no-ext-diff",
            "--no-color",
            "--src-prefix=a/",
            "--dst-prefix=b/",
        ]
    };
    let diff = diff_against(ws, base, options, &paths).await?;
    let diff = diff.trim_end();
    if status.is_empty() && diff.is_empty() {
        let none = match (ask.path.as_deref(), of.edited.is_some()) {
            (Some(path), _) => format!("No changes under {path}."),
            (None, true) => "No uncommitted changes.".to_string(),
            (None, false) => "No uncommitted or committed changes against base.".to_string(),
        };
        return Ok(format!("{head}\n\n{none}"));
    }
    let page = ask.page.unwrap_or(1).max(1);
    let mut whole = head.clone();
    if !status.is_empty() {
        whole.push_str(&format!(
            "\n\nStatus:\n{}",
            first_lines(status, STATUS, 200)
        ));
    }
    if ask.stat && !diff.is_empty() {
        let pages = chunks(diff, LIMIT - AROUND, LIMIT - AROUND);
        let Some(here) = pages.get(page - 1) else {
            return Err(no_page(page, pages.len()));
        };
        if pages.len() == 1 {
            return Ok(format!("{whole}\n\nDiff:\n{here}"));
        }
        let next = next_line(page, pages.len());
        // The status would take the room of the list it repeats.
        return Ok(format!(
            "{head}\n\nChanged files, page {page} of {}:\n{here}\n{next}",
            pages.len()
        ));
    }
    if !diff.is_empty() {
        whole.push_str(&format!("\n\nDiff:\n{diff}"));
    }
    if whole.chars().count() <= LIMIT {
        return if page == 1 {
            Ok(whole)
        } else {
            Err(no_page(page, 1))
        };
    }
    in_pages(&head, status.lines().count(), diff, &paths, page)
}

fn in_pages(
    head: &str,
    uncommitted: usize,
    diff: &str,
    paths: &[String],
    page: usize,
) -> Result<String, String> {
    let files = files_of(diff);
    // A lock file's diff says nothing its counts do not.
    let made = |file: &FileDiff| paths.is_empty() && generated(&file.name);
    let all_made = files.iter().all(made);
    let (left_out, shown): (Vec<&FileDiff>, Vec<&FileDiff>) =
        files.iter().partition(|file| !all_made && made(file));

    let (added, removed) = files
        .iter()
        .fold((0, 0), |(a, r), f| (a + f.added, r + f.removed));
    let mut list = format!("{} files changed, +{added} -{removed}", files.len());
    if uncommitted > 0 {
        list.push_str(&format!(", {uncommitted} not committed"));
    }
    list.push(':');
    for (at, file) in files.iter().enumerate() {
        let line = file.line();
        if list.chars().count() + line.chars().count() > LIST {
            list.push_str(&format!(
                "\nand {} more (stat:true lists them all)",
                files.len() - at
            ));
            break;
        }
        list.push('\n');
        list.push_str(&line);
    }
    let opening = format!("{head}\n\n{list}");
    let first = LIMIT
        .saturating_sub(opening.chars().count() + AROUND)
        .max(FIRST_AT_LEAST);
    let pages = pack(&shown, first, LIMIT - AROUND);
    let Some(here) = pages.get(page - 1) else {
        return Err(no_page(page, pages.len()));
    };
    let mut out = if page == 1 {
        opening
    } else {
        head.lines().next().unwrap_or_default().to_string()
    };
    out.push_str(&format!(
        "\n\nDiff, page {page} of {}:\n{}",
        pages.len(),
        here.text.trim_end()
    ));
    let later: Vec<&str> = shown
        .iter()
        .enumerate()
        .filter(|(at, _)| pages[page..].iter().any(|p| p.files.contains(at)))
        .map(|(_, file)| file.name.as_str())
        .collect();
    if !later.is_empty() {
        out.push_str(&format!(
            "\n\n{} Still to come: {}. path gives one file or folder.",
            next_line(page, pages.len()),
            names(&later)
        ));
    }
    if page == 1 && !left_out.is_empty() {
        let left_out: Vec<&str> = left_out.iter().map(|f| f.name.as_str()).collect();
        out.push_str(&format!(
            "\n\nGenerated, given only when named by path: {}.",
            names(&left_out)
        ));
    }
    Ok(out)
}

fn next_line(page: usize, pages: usize) -> String {
    if page < pages {
        format!("Next: page:{}.", page + 1)
    } else {
        String::new()
    }
}

fn no_page(page: usize, pages: usize) -> String {
    format!("There is no page {page}: this diff now takes {pages}.")
}

fn edited_line(edited: Option<&[String]>) -> String {
    match edited {
        Some([]) => " Its own edit tools changed no file; its commands may have.".into(),
        Some(files) => {
            let files: Vec<&str> = files.iter().map(String::as_str).collect();
            format!(
                " Its own edit tools changed: {}. Its commands may have changed others.",
                names(&files)
            )
        }
        None => String::new(),
    }
}

fn names(all: &[&str]) -> String {
    let mut out = String::new();
    for (at, name) in all.iter().enumerate() {
        if at > 0 && out.chars().count() + name.chars().count() > NAMES {
            out.push_str(&format!(" and {} more", all.len() - at));
            break;
        }
        if at > 0 {
            out.push_str(", ");
        }
        out.push_str(name);
    }
    out
}

/// At most `most` lines of `width` characters each.
fn first_lines(text: &str, most: usize, width: usize) -> String {
    let count = text.lines().count();
    let mut out: Vec<String> = text
        .lines()
        .take(most)
        .map(|line| line.chars().take(width).collect())
        .collect();
    if count > most {
        out.push(format!("and {} more", count - most));
    }
    out.join("\n")
}

/// Git's words for one file or folder of the worker's: only inside its
/// folder, and never read as a pattern or an option. A diff names files from
/// the repository's top, an agent may name them from the folder it knows, so
/// both are meant.
fn pathspecs(ws: &Path, asked: &str) -> Result<Vec<String>, String> {
    let given = Path::new(asked);
    let absolute = given.is_absolute() || given.has_root();
    let inside = if absolute {
        given
            .strip_prefix(ws)
            .map_err(|_| format!("{asked} is not in this worker's folder, {}.", ws.display()))?
    } else {
        given
    };
    let mut parts = Vec::new();
    for part in inside.components() {
        match part {
            Component::Normal(name) => parts.push(name.to_string_lossy().into_owned()),
            Component::CurDir => {}
            _ => return Err("path stays inside the worker's folder: no \"..\".".into()),
        }
    }
    if parts.is_empty() {
        return Ok(vec![".".into()]);
    }
    let path = parts.join("/");
    let mut specs = vec![format!(":(literal){path}")];
    if !absolute {
        specs.push(format!(":(top,literal){path}"));
    }
    Ok(specs)
}

/// Files a tool writes, whose diffs are long and seldom read.
fn generated(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    matches!(
        name,
        "package-lock.json"
            | "npm-shrinkwrap.json"
            | "yarn.lock"
            | "pnpm-lock.yaml"
            | "bun.lock"
            | "Cargo.lock"
            | "poetry.lock"
            | "uv.lock"
            | "composer.lock"
            | "Gemfile.lock"
            | "go.sum"
            | "flake.lock"
    ) || [".min.js", ".min.css", ".js.map", ".css.map"]
        .iter()
        .any(|end| name.ends_with(end))
}

/// One file's part of a diff.
#[derive(Debug)]
struct FileDiff {
    name: String,
    text: String,
    added: usize,
    removed: usize,
    binary: bool,
}

impl FileDiff {
    fn line(&self) -> String {
        if self.binary {
            format!("{} (binary)", self.name)
        } else {
            format!("{} +{} -{}", self.name, self.added, self.removed)
        }
    }
}

/// A diff by file. Inside a file every line starts with a sign or a space,
/// so a line that starts `diff --git` always opens the next one.
fn files_of(diff: &str) -> Vec<FileDiff> {
    let mut texts: Vec<String> = Vec::new();
    for line in diff.split_inclusive('\n') {
        if texts.is_empty() || line.starts_with("diff --git ") {
            texts.push(String::new());
        }
        if let Some(text) = texts.last_mut() {
            text.push_str(line);
        }
    }
    texts
        .into_iter()
        .filter(|text| !text.trim().is_empty())
        .map(|text| {
            let (mut added, mut removed, mut binary, mut inside) = (0, 0, false, false);
            for line in text.lines() {
                if line.starts_with("@@") {
                    inside = true;
                } else if inside {
                    added += usize::from(line.starts_with('+'));
                    removed += usize::from(line.starts_with('-'));
                } else {
                    binary |= line.starts_with("Binary files ");
                }
            }
            FileDiff {
                name: name_in(&text),
                text,
                added,
                removed,
                binary,
            }
        })
        .collect()
}

/// The file a part of a diff is about: its new name, or the one it had when
/// it is gone.
fn name_in(text: &str) -> String {
    let header = || text.lines().take_while(|line| !line.starts_with("@@"));
    let after = |start: &str| {
        header()
            .find_map(|line| line.strip_prefix(start))
            .map(|name| name.trim_end_matches('\t').to_string())
    };
    if let Some(name) = after("+++ b/")
        .or_else(|| after("--- a/"))
        .or_else(|| after("rename to "))
    {
        return name;
    }
    // No text changed (a mode, a binary file): `diff --git a/NAME b/NAME`.
    let first = text.lines().next().unwrap_or_default();
    let both = first.strip_prefix("diff --git a/").unwrap_or(first);
    let half = both.len().saturating_sub(" b/".len()) / 2;
    match (both.get(..half), both.get(half..)) {
        (Some(name), Some(rest)) if rest.strip_prefix(" b/") == Some(name) => name.to_string(),
        _ => both.to_string(),
    }
}

#[derive(Default)]
struct Page {
    text: String,
    size: usize,
    room: usize,
    /// Which of the files it holds something of.
    files: Vec<usize>,
}

impl Page {
    fn of(room: usize) -> Self {
        Self {
            room,
            ..Self::default()
        }
    }

    fn take(&mut self, file: usize, text: &str) {
        if !self.text.is_empty() && !self.text.ends_with('\n') {
            self.text.push('\n');
            self.size += 1;
        }
        self.text.push_str(text);
        self.size += text.chars().count();
        self.files.push(file);
    }
}

/// The files in pages: each whole on the first page with room for it. One too
/// long for any page is cut between lines, over pages of its own.
fn pack(files: &[&FileDiff], first: usize, other: usize) -> Vec<Page> {
    let size = |file: &FileDiff| file.text.chars().count();
    // With nothing that fits the first page whole, it gets the start of the
    // first file rather than nothing.
    let split_first = !files.iter().any(|file| size(file) < first);
    let mut pages = vec![Page::of(first)];
    for (at, file) in files.iter().enumerate() {
        let opens = split_first && at == 0;
        if !opens && size(file) < other {
            let size = size(file) + 1;
            match pages.iter_mut().find(|p| p.size + size <= p.room) {
                Some(page) => page.take(at, &file.text),
                None => {
                    let mut page = Page::of(other);
                    page.take(at, &file.text);
                    pages.push(page);
                }
            }
            continue;
        }
        let note = format!("[{}, continued]\n", file.name);
        let room = other.saturating_sub(note.chars().count() + 1);
        let start = if opens { first } else { room };
        for (n, part) in chunks(&file.text, start, room).iter().enumerate() {
            if n == 0 && opens {
                pages[0].take(at, part);
                continue;
            }
            let mut page = Page::of(other);
            if n == 0 {
                page.take(at, part);
            } else {
                page.take(at, &format!("{note}{part}"));
            }
            pages.push(page);
        }
    }
    pages
}

/// A text in parts of at most `first`, then `other` characters, cut between
/// lines; a line longer than a part is cut in it. Never empty.
fn chunks(text: &str, first: usize, other: usize) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut size = 0;
    for line in text.split_inclusive('\n') {
        let mut rest: Vec<char> = line.chars().collect();
        while !rest.is_empty() {
            let room = if out.len() == 1 { first } else { other }.max(1);
            if size + rest.len() <= room {
                size += rest.len();
                out.last_mut().expect("a part").extend(rest.drain(..));
            } else if size == 0 {
                out.last_mut().expect("a part").extend(rest.drain(..room));
                out.push(String::new());
            } else {
                out.push(String::new());
                size = 0;
            }
        }
    }
    if out.len() > 1 && out.last().is_some_and(String::is_empty) {
        out.pop();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a_file(name: &str, lines: usize) -> String {
        let mut text = format!(
            "diff --git a/{name} b/{name}\nindex 1..2 100644\n--- a/{name}\n+++ b/{name}\n@@ -1,2 +1,{lines} @@\n-old {name}\n"
        );
        for n in 0..lines {
            text.push_str(&format!("+{name} line {n} {}\n", "x".repeat(60)));
        }
        text
    }

    fn page(diff: &str, page: usize) -> Result<String, String> {
        in_pages("Worker \"W\" (/w):", 2, diff, &[], page)
    }

    #[test]
    fn a_long_diff_opens_with_every_file_and_reaches_all_of_them_page_by_page() {
        let diff: String = (0..12)
            .map(|n| a_file(&format!("src/f{n}.rs"), 50))
            .collect();
        let first = page(&diff, 1).unwrap();
        assert!(
            first.contains("12 files changed, +600 -12, 2 not committed:"),
            "{first}"
        );
        for n in 0..12 {
            assert!(first.contains(&format!("src/f{n}.rs +50 -1")), "{first}");
        }
        assert!(first.contains("Next: page:2."), "{first}");
        assert!(first.chars().count() <= LIMIT, "{}", first.chars().count());
        let mut all = first;
        let mut n = 2;
        while let Ok(more) = page(&diff, n) {
            assert!(more.chars().count() <= LIMIT);
            assert!(!more.contains("files changed"));
            all.push_str(&more);
            n += 1;
        }
        assert!(n > 3);
        for f in 0..12 {
            for line in 0..50 {
                let line = format!("+src/f{f}.rs line {line} ");
                assert_eq!(all.matches(&line).count(), 1, "{line}");
            }
        }
        assert!(page(&diff, n).unwrap_err().contains("no page"));
    }

    #[test]
    fn a_file_longer_than_a_page_is_given_in_parts() {
        let diff = a_file("big.rs", 600);
        let mut all = String::new();
        let mut n = 1;
        while let Ok(more) = page(&diff, n) {
            assert!(more.chars().count() <= LIMIT);
            all.push_str(&more);
            n += 1;
        }
        assert!(n > 4);
        assert!(page(&diff, 1).unwrap().contains("+big.rs line 0 "));
        assert!(page(&diff, 2).unwrap().contains("[big.rs, continued]"));
        for line in 0..600 {
            let line = format!("+big.rs line {line} ");
            assert_eq!(all.matches(&line).count(), 1, "{line}");
        }
    }

    #[test]
    fn a_lock_file_is_counted_and_given_only_when_asked_for() {
        let diff = format!("{}{}", a_file("Cargo.lock", 400), a_file("src/a.rs", 20));
        let first = page(&diff, 1).unwrap();
        assert!(first.contains("Cargo.lock +400 -1"), "{first}");
        assert!(first.contains("+src/a.rs line 0"), "{first}");
        assert!(!first.contains("+Cargo.lock line 0"));
        assert!(first.contains("named by path: Cargo.lock."), "{first}");
        let asked = in_pages("W", 0, &diff, &["Cargo.lock".into()], 1).unwrap();
        assert!(asked.contains("page 1 of"), "{asked}");
        // Alone, it is the diff.
        let alone = page(&a_file("Cargo.lock", 400), 1).unwrap();
        assert!(alone.contains("+Cargo.lock line 0"), "{alone}");
    }

    #[test]
    fn a_files_name_is_read_whatever_happened_to_it() {
        for (text, name) in [
            (
                "diff --git a/a b.rs b/a b.rs\n--- a/a b.rs\t\n+++ b/a b.rs\t\n@@ -1 +1 @@\n",
                "a b.rs",
            ),
            (
                "diff --git a/x b/x\ndeleted file mode 100644\n--- a/x\n+++ /dev/null\n@@ -1 +0,0 @@\n-+++ b/y\n",
                "x",
            ),
            (
                "diff --git a/o b/n\nsimilarity index 100%\nrename from o\nrename to n\n",
                "n",
            ),
            (
                "diff --git a/p.png b/p.png\nBinary files a/p.png and b/p.png differ\n",
                "p.png",
            ),
            (
                "diff --git a/run.sh b/run.sh\nold mode 100644\nnew mode 100755\n",
                "run.sh",
            ),
        ] {
            assert_eq!(name_in(text), name, "{text}");
        }
        let files = files_of(&format!("{}{}", a_file("a", 3), a_file("b", 1)));
        assert_eq!(files.len(), 2);
        assert_eq!((files[0].added, files[0].removed), (3, 1));
    }

    #[test]
    fn a_path_stays_in_the_workers_folder_and_is_no_pattern() {
        let ws = std::env::temp_dir().join("rma-worker");
        assert_eq!(
            pathspecs(&ws, "src/*.rs").unwrap(),
            [":(literal)src/*.rs", ":(top,literal)src/*.rs"]
        );
        let whole = ws.join("src").join("a.rs");
        assert_eq!(
            pathspecs(&ws, &whole.to_string_lossy()).unwrap(),
            [":(literal)src/a.rs"]
        );
        assert_eq!(pathspecs(&ws, "./").unwrap(), ["."]);
        assert!(pathspecs(&ws, "../other").is_err());
        assert!(pathspecs(&ws, "src/../../other").is_err());
        assert!(pathspecs(&ws, &std::env::temp_dir().to_string_lossy()).is_err());
        // Git's own magic is only a name here.
        assert_eq!(
            pathspecs(&ws, ":(exclude)a").unwrap()[0],
            ":(literal):(exclude)a"
        );
    }

    #[test]
    fn a_text_is_cut_between_lines_and_loses_nothing() {
        let text = "one\ntwo\nthree\nfour";
        let parts = chunks(text, 8, 6);
        assert_eq!(parts, ["one\ntwo\n", "three\n", "four"]);
        assert_eq!(chunks("abcdefgh", 3, 4).concat(), "abcdefgh");
        assert_eq!(chunks("", 3, 3), [""]);
    }

    fn git(dir: &Path, args: &[&str]) {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .expect("git runs");
        assert!(out.status.success(), "{args:?}: {out:?}");
    }

    #[tokio::test]
    async fn a_shared_folders_diff_says_so_and_takes_a_path() {
        let dir = tempfile::tempdir().unwrap();
        let ws = dir.path();
        git(ws, &["init", "-b", "main"]);
        git(ws, &["config", "user.email", "test@example.com"]);
        git(ws, &["config", "user.name", "Test"]);
        std::fs::create_dir_all(ws.join("src")).unwrap();
        std::fs::write(ws.join("src/a.rs"), "a\n").unwrap();
        std::fs::write(ws.join("b.rs"), "b\n").unwrap();
        git(ws, &["add", "-A"]);
        git(ws, &["commit", "-m", "initial"]);
        let of = Changes {
            title: "W",
            ws,
            branch: None,
            base: None,
            edited: Some(vec!["src/a.rs".into()]),
        };
        let clean = render(&of, &DiffAsk::default()).await.unwrap();
        assert!(clean.contains("No uncommitted changes."), "{clean}");
        std::fs::write(ws.join("src/a.rs"), "a changed\n").unwrap();
        std::fs::write(ws.join("b.rs"), "b changed\n").unwrap();
        let all = render(&of, &DiffAsk::default()).await.unwrap();
        assert!(all.contains("whoever changed it"), "{all}");
        assert!(all.contains("edit tools changed: src/a.rs."), "{all}");
        assert!(all.contains("+a changed") && all.contains("+b changed"));
        let one = DiffAsk {
            path: Some("src".into()),
            ..DiffAsk::default()
        };
        let one = render(&of, &one).await.unwrap();
        assert!(one.contains("+a changed") && !one.contains("+b changed"));
        let none = DiffAsk {
            path: Some("docs".into()),
            ..DiffAsk::default()
        };
        let none = render(&of, &none).await.unwrap();
        assert!(none.contains("No changes under docs."), "{none}");
        let stat = DiffAsk {
            stat: true,
            ..DiffAsk::default()
        };
        let stat = render(&of, &stat).await.unwrap();
        assert!(
            stat.contains("b.rs |") || stat.contains("b.rs     |"),
            "{stat}"
        );
        assert!(!stat.contains("+b changed"), "{stat}");
    }
}

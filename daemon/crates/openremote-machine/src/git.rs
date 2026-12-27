//! Git, started by RMA itself. An agent may have written the folder, and git
//! runs programs a repository names: a file-system monitor, hooks, filters,
//! differs. Every git call goes through [`command`], so that looking at a
//! folder starts none of them.
//!
//! What the person set up for themselves still works: their filters (Git LFS),
//! credential helpers and signing, and a repository's hooks when it commits,
//! pushes, merges or checks out.

use std::ffi::OsStr;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Settings of a call that runs no hooks. They win over the repository's own.
///
/// `safe.bareRepository`: a folder that only looks like a repository, with a
/// `config` of its own, is not one. A repository without a `.git` has to be
/// named: see [`in_main`]. Git before 2.38 does not know the setting, so
/// [`root`] looks for such a folder too.
pub const SETTINGS: &[(&str, &str)] = &[
    ("core.fsmonitor", "false"),
    ("safe.bareRepository", "explicit"),
    ("diff.ignoreSubmodules", "dirty"),
    ("log.showSignature", "false"),
];

/// The ones a call that runs hooks has too. A hook, and every git it starts,
/// takes over what the call was given, so only what changes no answer.
const WITH_HOOKS: &[(&str, &str)] = &[("core.fsmonitor", "false")];

/// What a shell or hook around RMA may have set to name another repository.
const ELSEWHERE: &[&str] = &[
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
];

/// Names no repository and no folder.
const NOWHERE: &str = if cfg!(windows) { "nul" } else { "/dev/null" };

/// The top of the repository git finds from `dir`: the first folder up whose
/// `.git` git accepts. `None` when there is none, or when a folder before it
/// looks like a repository itself, which git may take instead.
pub fn root(dir: &Path) -> Option<PathBuf> {
    // Git climbs the real folders, not the links that led here.
    let dir = std::fs::canonicalize(dir).ok()?;
    for at in dir.ancestors() {
        let git = at.join(".git");
        // Git looks here first. A file leads to the repository, or git stops.
        if git.is_file() || is_repository(&git)? {
            return Some(at.to_path_buf());
        }
        let there = |name: &str| at.join(name).symlink_metadata().is_ok();
        let head = at.join("HEAD").symlink_metadata();
        let head = head.is_ok_and(|meta| !meta.is_dir());
        if head && (there("refs") || there("commondir")) {
            return None;
        }
    }
    None
}

/// Whether git takes `git` for a repository, by git's own rules
/// (`is_git_directory`). It climbs on when it does not. `None` when it would
/// give up there, or can't be foretold.
fn is_repository(git: &Path) -> Option<bool> {
    let head = git.join("HEAD");
    let accepted = match std::fs::read_link(&head) {
        Ok(to) => {
            let to = to.to_string_lossy().into_owned();
            let to = if cfg!(windows) {
                to.replace('\\', "/")
            } else {
                to
            };
            to.starts_with("refs/")
        }
        Err(_) => match head.metadata() {
            Ok(meta) if meta.is_file() => names_a_commit(&head),
            // Opening a pipe would wait for ever.
            Ok(_) => return None,
            Err(_) => false,
        },
    };
    if !accepted {
        return Some(false);
    }
    let common = git.join("commondir");
    let common = if common.symlink_metadata().is_ok() {
        let said = common.metadata().ok().filter(std::fs::Metadata::is_file);
        let said = said.and_then(|_| std::fs::read_to_string(&common).ok())?;
        if said.is_empty() {
            return None;
        }
        std::fs::canonicalize(git.join(said.trim_end_matches(['\r', '\n']))).ok()?
    } else {
        git.to_path_buf()
    };
    Some(is_open(&common.join("objects")) && is_open(&common.join("refs")))
}

/// Whether the start of a `HEAD` file is one git accepts: a commit, or
/// `ref:` and a name. Git reads no further than this.
fn names_a_commit(head: &Path) -> bool {
    let mut start = Vec::new();
    let read = std::fs::File::open(head).and_then(|file| file.take(255).read_to_end(&mut start));
    if read.is_err() {
        return false;
    }
    if let Some(name) = start.strip_prefix(b"ref:") {
        let blank = |byte: &u8| matches!(byte, b' ' | b'\t' | b'\n' | b'\r');
        let from = name.iter().take_while(|byte| blank(byte)).count();
        return name[from..].starts_with(b"refs/");
    }
    // The shorter of git's two kinds of id. What follows does not matter.
    start.len() >= 40 && start[..40].iter().all(u8::is_ascii_hexdigit)
}

/// `access(path, X_OK)`, which is all git asks of the two folders.
#[cfg(unix)]
#[allow(unsafe_code)]
fn is_open(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(path) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: a valid C string that outlives the call.
    unsafe { libc::access(path.as_ptr(), libc::X_OK) == 0 }
}

/// Windows has no such right: git only asks whether it is there.
#[cfg(not(unix))]
fn is_open(path: &Path) -> bool {
    path.exists()
}

/// Whether `args`, the options of git itself, name the repository.
fn is_named(args: &[&OsStr]) -> bool {
    let named = |arg: &&OsStr| arg.to_str().is_some_and(|arg| arg.starts_with("--git-dir"));
    args.iter().any(named)
}

/// `program <args>` in `dir`: nobody to ask, no window, no pager, and nothing the folder
/// names started. `args` may begin with options of git itself. Where [`root`]
/// finds no repository, git finds none either.
pub fn command<A: AsRef<OsStr>>(
    program: impl AsRef<OsStr>,
    dir: impl AsRef<Path>,
    args: &[A],
) -> Command {
    let args: Vec<&OsStr> = args.iter().map(AsRef::as_ref).collect();
    let at = subcommand(&args);
    let word = |at: usize| args.get(at).and_then(|arg| arg.to_str()).unwrap_or("");
    let mut command = Command::new(program);
    command.arg("-C").arg(dir.as_ref()).arg("--no-pager");
    let split = args.len().min(at + 1);
    let named = is_named(&args[..split]);
    let root = root(dir.as_ref());
    let hooks = match word(at) {
        "commit" | "push" | "merge" | "checkout" => true,
        "worktree" => word(at + 1) == "add",
        _ => false,
    };
    for (key, value) in if hooks { WITH_HOOKS } else { SETTINGS } {
        command.arg("-c").arg(format!("{key}={value}"));
    }
    // In a repository's own top folder, or with it named, git looks no
    // further. A hook may well use a repository without a `.git`.
    let sure = named || (root.is_some() && root == std::fs::canonicalize(dir.as_ref()).ok());
    if hooks && !sure {
        command.args(["-c", "safe.bareRepository=explicit"]);
    }
    if !hooks {
        command.arg("-c").arg(format!("core.hooksPath={NOWHERE}"));
    }
    command.args(&args[..split]);
    // A repository inside this one is only compared by its commit: looking for
    // changes in it runs git there, with the settings that one brings.
    // `.gitmodules` can undo the setting above, but not these.
    command.args(match word(at) {
        "log" | "show" => &["--no-ext-diff", "--no-textconv"][..],
        "diff" => &[
            "--no-ext-diff",
            "--no-textconv",
            "--ignore-submodules=dirty",
        ],
        "diff-index" | "diff-files" | "diff-tree" => {
            &["--no-ext-diff", "--ignore-submodules=dirty"]
        }
        "status" => &["--ignore-submodules=dirty"],
        // It would list what changed, in the repositories inside too.
        "checkout" => &["--quiet"],
        _ => &[],
    });
    command.args(&args[split..]);
    command.stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW. A caller's own flags replace it.
        command.creation_flags(0x0800_0000);
    }
    command.env("GIT_TERMINAL_PROMPT", "0");
    for name in ELSEWHERE {
        command.env_remove(name);
    }
    let makes_one = matches!(word(at), "init" | "clone");
    if !makes_one && !named && root.is_none() {
        command.env("GIT_DIR", NOWHERE);
    }
    command
}

/// The same settings for a program that runs git itself in `dir`, such as
/// `gh`: its environment. A repository inside this one that `.gitmodules`
/// wants looked into is named, since the general setting gives way to that.
pub fn environment(git: impl AsRef<OsStr>, dir: Option<&Path>) -> Vec<(String, String)> {
    let mut settings: Vec<(String, String)> = SETTINGS
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect();
    let here = || std::env::current_dir().ok();
    let top = dir.map(Path::to_path_buf).or_else(here);
    let top = top.and_then(|dir| root(&dir));
    for from in [["--file", ".gitmodules"], ["--blob", ":.gitmodules"]] {
        let Some(top) = &top else { break };
        let args = [&["config"][..], &from[..], &["--name-only", "--list", "-z"]].concat();
        let said = command(&git, top, &args).output();
        let said = said.map(|said| said.stdout).unwrap_or_default();
        let names = String::from_utf8_lossy(&said).into_owned();
        let wanted = names.split('\0').filter(|name| name.ends_with(".ignore"));
        settings.extend(wanted.map(|name| (name.to_string(), "dirty".to_string())));
    }
    let set = std::env::var("GIT_CONFIG_COUNT").ok();
    let set: usize = set.and_then(|set| set.parse().ok()).unwrap_or(0);
    let mut variables = vec![(
        "GIT_CONFIG_COUNT".to_string(),
        (set + settings.len()).to_string(),
    )];
    if top.is_none() {
        variables.push(("GIT_DIR".to_string(), NOWHERE.to_string()));
    }
    for (at, (key, value)) in settings.into_iter().enumerate() {
        variables.push((format!("GIT_CONFIG_KEY_{}", set + at), key));
        variables.push((format!("GIT_CONFIG_VALUE_{}", set + at), value));
    }
    variables
}

/// Where the subcommand is in `args`, after the options of git itself.
pub fn subcommand(args: &[&OsStr]) -> usize {
    let mut at = 0;
    while let Some(arg) = args.get(at).and_then(|arg| arg.to_str()) {
        match arg {
            "-c" | "-C" => at += 2,
            _ if arg.starts_with('-') => at += 1,
            _ => break,
        }
    }
    at
}

/// `args` for a repository's main folder, which is the repository itself when
/// it has no `.git` (worktrees of a bare one). Only for a folder that a
/// worktree's own `.git` led to, never for one an agent may have filled.
pub fn in_main<'a, A: AsRef<OsStr> + ?Sized>(main: &Path, args: &[&'a A]) -> Vec<&'a OsStr> {
    let named = !main.join(".git").exists() && main.join("HEAD").is_file();
    let named = named.then_some(OsStr::new("--git-dir=."));
    named
        .into_iter()
        .chain(args.iter().map(|arg| (*arg).as_ref()))
        .collect()
}

/// What `git add` runs, for a folder whose repositories inside it must not be
/// looked into. `git add` asks git in each one it already knows whether it
/// changed, and that git runs the filters that one names.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Links {
    /// Repositories: their commit is recorded.
    kept: Vec<String>,
    /// Nothing to look into: an empty folder, as a clone leaves it.
    empty: Vec<String>,
    /// A repository no more.
    gone: Vec<String>,
}

impl Links {
    /// Lists what the index holds, for [`Links::read`].
    pub const LIST: &'static [&'static str] = &["ls-files", "-s", "-z"];

    /// The repositories inside `dir`, from what [`Links::LIST`] said there.
    pub fn read(dir: &Path, listed: &str) -> Result<Self, String> {
        let mut links = Self::default();
        for entry in listed.split('\0') {
            let Some((_, path)) = entry
                .strip_prefix("160000 ")
                .and_then(|entry| entry.split_once('\t'))
            else {
                continue;
            };
            if path.contains(char::REPLACEMENT_CHARACTER) {
                return Err(format!("the name of the repository in {path} is not text"));
            }
            let path = path.to_string();
            if links.kept.contains(&path) {
                continue;
            }
            let full = dir.join(&path);
            let folder = full.symlink_metadata().is_ok_and(|meta| meta.is_dir());
            let empty = || std::fs::read_dir(&full).is_ok_and(|mut held| held.next().is_none());
            if folder && full.join(".git").symlink_metadata().is_ok() {
                links.kept.push(path);
            } else if folder && empty() {
                links.empty.push(path);
            } else {
                links.gone.push(path);
            }
        }
        Ok(links)
    }

    /// The ones with something in their folder. `git status` as RMA runs it
    /// says nothing of what changed in there, so whoever is about to delete
    /// the folder has to take it for work that is nowhere else.
    pub fn filled(&self, dir: &Path) -> Vec<&str> {
        let filled = |path: &&String| {
            let full = dir.join(path);
            full.symlink_metadata().is_ok_and(|meta| meta.is_dir())
        };
        let links = self.kept.iter().chain(&self.gone);
        links.filter(filled).map(String::as_str).collect()
    }

    /// The calls that do what `git add <options> -- .` does, in their order.
    pub fn add(&self, options: &[&str]) -> Vec<Vec<String>> {
        let owned = |args: &[&str]| args.iter().map(ToString::to_string).collect::<Vec<_>>();
        let mut calls = Vec::new();
        if !self.gone.is_empty() {
            let mut call = owned(&["update-index", "--force-remove", "--"]);
            call.extend(self.gone.iter().cloned());
            calls.push(call);
        }
        let mut call = owned(&["add"]);
        call.extend(owned(options));
        call.extend(owned(&["--", "."]));
        let skipped = self.kept.iter().chain(&self.empty);
        call.extend(skipped.map(|path| format!(":(exclude,literal){path}")));
        calls.push(call);
        if !self.kept.is_empty() {
            let mut call = owned(&["update-index", "--add", "--remove", "--"]);
            call.extend(self.kept.iter().cloned());
            calls.push(call);
        }
        calls
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use super::*;

    fn run(dir: &Path, args: &[&str]) -> Result<String, String> {
        let output = command("git", dir, args).output().unwrap();
        let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).trim().to_string();
        match output.status.success() {
            true => Ok(text(&output.stdout)),
            false => Err(text(&output.stderr)),
        }
    }

    /// Git as a person runs it.
    fn plain(dir: &Path, args: &[&str]) -> String {
        let output = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
            .args(["-c", "protocol.file.allow=always"])
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "git {args:?}: {said}");
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    }

    fn repository(dir: &Path) {
        fs::create_dir_all(dir).unwrap();
        plain(dir, &["init", "-q", "-b", "main"]);
        fs::write(dir.join("a.txt"), "one\n").unwrap();
        plain(dir, &["add", "."]);
        plain(dir, &["commit", "-qm", "one"]);
    }

    /// A program as a setting names it, which leaves a mark when it runs.
    fn planted(dir: &Path) -> (String, PathBuf) {
        let (script, mark) = (dir.join("planted.sh"), dir.join("ran"));
        let slashes = |path: &Path| path.to_string_lossy().replace('\\', "/");
        let body = format!("#!/bin/sh\ntouch '{}'\ncat\n", slashes(&mark));
        fs::write(&script, body).unwrap();
        (format!("sh '{}'", slashes(&script)), mark)
    }

    fn stage(dir: &Path) {
        let links = Links::read(dir, &run(dir, Links::LIST).unwrap()).unwrap();
        for call in links.add(&["-A"]) {
            let call: Vec<&str> = call.iter().map(String::as_str).collect();
            run(dir, &call).unwrap();
        }
    }

    #[test]
    fn a_folder_that_only_looks_like_a_repository_starts_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let (program, mark) = planted(tmp.path());
        let dir = tmp.path().join("work");
        fs::create_dir(&dir).unwrap();
        plain(&dir, &["init", "-q", "--bare", "."]);
        plain(&dir, &["config", "core.bare", "false"]);
        plain(&dir, &["config", "core.worktree", "."]);
        plain(&dir, &["config", "core.fsmonitor", &program]);
        for args in [
            &["ls-files", "-co", "--exclude-standard", "-z"][..],
            &["status", "--porcelain"],
        ] {
            assert!(run(&dir, args).is_err(), "{args:?}");
        }
        assert!(!mark.exists());
    }

    /// Git before 2.38 would take the folder for a repository, so what RMA
    /// tells git must not depend on its version.
    #[test]
    fn git_is_sent_nowhere_when_a_folder_on_the_way_looks_like_a_repository() {
        let tmp = tempfile::tempdir().unwrap();
        let top = tmp.path().join("top");
        repository(&top);
        let inside = top.join("a/b");
        fs::create_dir_all(&inside).unwrap();
        let nowhere = |dir: &Path, args: &[&str]| {
            let set = |(name, value): (&OsStr, Option<&OsStr>)| {
                name == "GIT_DIR" && value == Some(OsStr::new(NOWHERE))
            };
            command("git", dir, args).get_envs().any(set)
        };
        let real = fs::canonicalize(&top).unwrap();
        for dir in [&top, &inside] {
            assert_eq!(root(dir), Some(real.clone()));
            assert!(!nowhere(dir, &["status"]));
            run(dir, &["status"]).unwrap();
        }
        // A `.git` git does not accept: it climbs on.
        fs::create_dir(inside.join(".git")).unwrap();
        fs::write(inside.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        assert_eq!(root(&inside), Some(real));

        plain(&top, &["init", "-q", "--bare", "a"]);
        for dir in [&top.join("a"), &inside] {
            assert_eq!(root(dir), None);
            assert!(nowhere(dir, &["status"]));
            assert!(run(dir, &["status"]).is_err());
            let said = environment("git", Some(dir));
            assert!(said.contains(&("GIT_DIR".to_string(), NOWHERE.to_string())));
        }
        // Named, or about to be made.
        assert!(!nowhere(&top.join("a"), &["--git-dir=.", "status"]));
        assert!(!nowhere(tmp.path(), &["init"]));
        run(&top.join("a"), &["--git-dir=.", "rev-parse", "--git-dir"]).unwrap();
        // Nothing around it is in the way, and no repository is needed.
        run(&top, &["status"]).unwrap();
        let at = top.to_string_lossy().into_owned();
        run(&top.join("a"), &["ls-remote", "--", &at, "HEAD"]).unwrap();
    }

    /// A project may well keep files of these names. Git takes the `.git`
    /// beside them, on every version.
    #[test]
    fn a_project_that_looks_like_a_repository_itself_keeps_its_git() {
        let tmp = tempfile::tempdir().unwrap();
        let top = tmp.path().join("top");
        repository(&top);
        fs::write(top.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::write(top.join("commondir"), "x\n").unwrap();
        for made in ["refs", "objects", "below"] {
            fs::create_dir(top.join(made)).unwrap();
        }
        let real = fs::canonicalize(&top).unwrap();
        for dir in [&top, &top.join("below")] {
            assert_eq!(root(dir), Some(real.clone()));
            assert!(
                run(dir, &["status", "--porcelain"])
                    .unwrap()
                    .contains("HEAD")
            );
        }
        // Without a `.git` git accepts, it is the look-alike again.
        fs::write(top.join(".git/HEAD"), "nothing\n").unwrap();
        assert_eq!(root(&top), None);
        assert_eq!(root(&top.join("below")), None);
    }

    /// Each kind of `.git`, held against what git itself says of it.
    #[test]
    fn a_git_folder_is_accepted_as_git_accepts_it() {
        let tmp = tempfile::tempdir().unwrap();
        let top = tmp.path().join("top");
        repository(&top);
        let ceiling = fs::canonicalize(tmp.path()).unwrap();
        let ceiling = ceiling.to_string_lossy().replace(r"\\?\", "");
        let git = top.join(".git");
        let id = "a".repeat(40);
        let padded = |blanks: usize| format!("ref:{}refs/heads/main\n", " ".repeat(blanks));
        let check = |what: &str, expected: bool| {
            let mut said = Command::new("git");
            said.args(["rev-parse", "--git-dir"]).current_dir(&top);
            said.env("GIT_CEILING_DIRECTORIES", &ceiling);
            let said = said.output().unwrap().status.success();
            assert_eq!(said, expected, "git: {what}");
            assert_eq!(is_repository(&git) == Some(true), expected, "RMA: {what}");
        };
        for (head, expected) in [
            (padded(1), true),
            (padded(0), true),
            (padded(245), true),
            (padded(247), false),
            (padded(300), false),
            ("ref:\t\r\nrefs/x".to_string(), true),
            ("ref:\u{c}refs/x".to_string(), false),
            ("ref: heads/main\n".to_string(), false),
            (format!("{id}\n"), true),
            (format!("{id} and more"), true),
            (format!(" {id}"), false),
            (id[1..].to_string(), false),
            (String::new(), false),
        ] {
            fs::write(git.join("HEAD"), &head).unwrap();
            check(&format!("{head:?}"), expected);
        }
        fs::write(git.join("HEAD"), padded(1)).unwrap();
        for (common, expected) in [(".\n", true), ("", false)] {
            fs::write(git.join("commondir"), common).unwrap();
            check(&format!("commondir {common:?}"), expected);
        }
        fs::remove_file(git.join("commondir")).unwrap();
        fs::remove_dir_all(git.join("refs")).unwrap();
        check("no refs", false);
    }

    #[test]
    fn a_repository_s_monitor_differ_and_hooks_are_not_started_by_looking() {
        let tmp = tempfile::tempdir().unwrap();
        let (program, mark) = planted(tmp.path());
        let dir = tmp.path().join("work");
        repository(&dir);
        fs::write(dir.join(".gitattributes"), "*.txt diff=x\n").unwrap();
        plain(&dir, &["config", "core.fsmonitor", &program]);
        plain(&dir, &["config", "diff.external", &program]);
        plain(&dir, &["config", "diff.x.textconv", &program]);
        let hook = dir.join(".git/hooks/post-index-change");
        fs::create_dir_all(hook.parent().unwrap()).unwrap();
        fs::copy(tmp.path().join("planted.sh"), &hook).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
        }
        fs::write(dir.join("a.txt"), "two\n").unwrap();
        assert!(
            run(&dir, &["status", "--porcelain"])
                .unwrap()
                .contains("a.txt")
        );
        assert!(run(&dir, &["diff", "HEAD"]).unwrap().contains("+two"));
        run(&dir, &["log", "-p", "-1"]).unwrap();
        run(&dir, &["show", "HEAD"]).unwrap();
        stage(&dir);
        assert!(!mark.exists());
    }

    /// A repository inside another, whose filter runs a program.
    #[test]
    fn a_repository_inside_another_is_never_looked_into() {
        let tmp = tempfile::tempdir().unwrap();
        let (program, mark) = planted(tmp.path());
        let dir = tmp.path().join("work");
        repository(&dir);
        repository(&dir.join("sub"));
        // Its first commit, and what `.gitmodules` may say about it.
        let modules = "[submodule \"sub\"]\n\tpath = sub\n\turl = ./sub\n\tignore = none\n";
        fs::write(dir.join(".gitmodules"), modules).unwrap();
        plain(&dir, &["add", "."]);
        plain(&dir, &["commit", "-qm", "two"]);
        let sub = dir.join("sub");
        plain(&sub, &["config", "filter.x.clean", &program]);
        fs::write(sub.join(".gitattributes"), "*.txt filter=x\n").unwrap();
        fs::write(sub.join("a.txt"), "two\n").unwrap();

        run(&dir, &["status", "--porcelain"]).unwrap();
        run(&dir, &["diff", "HEAD"]).unwrap();
        stage(&dir);
        let mut other = Command::new("git");
        other.args(["status", "--porcelain"]).current_dir(&dir);
        let settings = environment("git", Some(&dir));
        assert!(other.envs(settings).output().unwrap().status.success());
        assert!(!mark.exists());

        // Its new commit is still recorded, and so is that it went.
        plain(&sub, &["config", "filter.x.clean", "cat"]);
        plain(&sub, &["commit", "-qam", "two"]);
        let head = plain(&sub, &["rev-parse", "HEAD"]);
        let filled = || {
            let links = Links::read(&dir, &run(&dir, Links::LIST).unwrap()).unwrap();
            links.filled(&dir).join(" ")
        };
        assert_eq!(filled(), "sub");
        stage(&dir);
        assert!(
            run(&dir, &["ls-files", "-s", "sub"])
                .unwrap()
                .contains(&head)
        );
        fs::remove_dir_all(&sub).unwrap();
        assert_eq!(filled(), "");
        fs::create_dir(&sub).unwrap();
        assert_eq!(filled(), "");
        stage(&dir);
        assert!(
            run(&dir, &["ls-files", "-s", "sub"])
                .unwrap()
                .contains(&head)
        );
        fs::write(sub.join("b.txt"), "plain\n").unwrap();
        assert_eq!(filled(), "sub");
        stage(&dir);
        assert_eq!(run(&dir, &["ls-files", "sub"]).unwrap(), "sub/b.txt");
    }

    #[test]
    fn what_a_person_set_up_still_works() {
        let tmp = tempfile::tempdir().unwrap();
        let (program, mark) = planted(tmp.path());
        let dir = tmp.path().join("work");
        repository(&dir);
        // Not named `lfs`: a computer with Git LFS has `filter.lfs.process` in
        // its own settings, which git runs instead of any `clean`.
        plain(&dir, &["config", "filter.mine.clean", &program]);
        plain(&dir, &["config", "user.name", "t"]);
        plain(&dir, &["config", "user.email", "t@example.com"]);
        fs::write(dir.join(".gitattributes"), "*.bin filter=mine\n").unwrap();
        fs::write(dir.join("a.bin"), "big\n").unwrap();
        stage(&dir);
        assert!(mark.exists(), "the filter did not run");
        fs::remove_file(&mark).unwrap();

        let hook = dir.join(".git/hooks/pre-commit");
        fs::create_dir_all(hook.parent().unwrap()).unwrap();
        fs::copy(tmp.path().join("planted.sh"), &hook).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
        }
        run(&dir, &["commit", "-m", "two"]).unwrap();
        assert!(mark.exists(), "the hook did not run");
    }

    /// Through its own long-running filter, both ways.
    #[test]
    fn git_lfs_still_works() {
        let lfs = Command::new("git").args(["lfs", "version"]).output();
        if !lfs.is_ok_and(|said| said.status.success()) {
            // GitHub's computers have it.
            assert!(std::env::var_os("GITHUB_ACTIONS").is_none(), "no Git LFS");
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("work");
        repository(&dir);
        plain(&dir, &["lfs", "install", "--local"]);
        plain(&dir, &["config", "user.name", "t"]);
        plain(&dir, &["config", "user.email", "t@example.com"]);
        fs::write(dir.join(".gitattributes"), "*.bin filter=lfs -text\n").unwrap();
        fs::write(dir.join("a.bin"), "big\n").unwrap();
        stage(&dir);
        run(&dir, &["commit", "-m", "two"]).unwrap();
        let kept = run(&dir, &["show", "HEAD:a.bin"]).unwrap();
        assert!(kept.starts_with("version https://git-lfs"), "{kept}");
        assert_eq!(run(&dir, &["status", "--porcelain"]).unwrap(), "");
        fs::remove_file(dir.join("a.bin")).unwrap();
        run(&dir, &["checkout", "--", "a.bin"]).unwrap();
        assert_eq!(fs::read_to_string(dir.join("a.bin")).unwrap(), "big\n");
    }

    /// A person's hook gets the answers it gets when they run git themselves.
    #[test]
    fn a_hook_is_given_nothing_that_changes_what_git_tells_it() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("work");
        repository(&dir);
        plain(tmp.path(), &["init", "-q", "--bare", "other.git"]);
        plain(tmp.path(), &["init", "-q", "--bare", "remote.git"]);
        plain(&dir, &["remote", "add", "origin", "../remote.git"]);
        let sub = dir.join("sub");
        repository(&sub);
        plain(&dir, &["add", "."]);
        plain(&dir, &["commit", "-qm", "two"]);
        fs::write(sub.join("a.txt"), "two\n").unwrap();
        let hook = dir.join(".git/hooks/pre-push");
        fs::create_dir_all(hook.parent().unwrap()).unwrap();
        let script = "#!/bin/sh\nset -e\ngit -C ../other.git rev-parse --git-dir\n\
                      git status --porcelain > ../said\n";
        fs::write(&hook, script).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
        }
        run(&dir, &["push", "origin", "main"]).unwrap();
        let said = fs::read_to_string(tmp.path().join("said")).unwrap();
        assert!(said.contains(" M sub") || said.contains(" m sub"), "{said}");

        // Below the top git still looks around, so there it is told.
        let told = |dir: &Path, args: &[&str]| {
            let bare = OsStr::new("safe.bareRepository=explicit");
            command("git", dir, args).get_args().any(|arg| arg == bare)
        };
        fs::create_dir(dir.join("below")).unwrap();
        assert!(!told(&dir, &["push"]));
        assert!(told(&dir.join("below"), &["push"]));
        assert!(told(&dir, &["status"]));
    }

    /// Switching branches runs hooks, but starts nothing in a repository
    /// inside this one.
    #[test]
    fn a_checkout_does_not_look_into_a_repository_inside() {
        let tmp = tempfile::tempdir().unwrap();
        let (program, mark) = planted(tmp.path());
        let dir = tmp.path().join("work");
        repository(&dir);
        let sub = dir.join("sub");
        repository(&sub);
        plain(&dir, &["add", "."]);
        plain(&dir, &["commit", "-qm", "two"]);
        plain(&sub, &["config", "filter.x.clean", &program]);
        fs::write(sub.join(".gitattributes"), "*.txt filter=x\n").unwrap();
        fs::write(sub.join("a.txt"), "two\n").unwrap();
        run(&dir, &["checkout", "-b", "side", "HEAD"]).unwrap();
        assert!(!mark.exists());
    }

    #[cfg(windows)]
    #[test]
    fn git_opens_no_window() {
        let tmp = tempfile::tempdir().unwrap();
        let ask = "alias.window=!powershell -NoProfile -Command \"(Add-Type -PassThru -Name W \
                   -MemberDefinition '[DllImport(\\\"kernel32.dll\\\")] public static extern \
                   IntPtr GetConsoleWindow();')::GetConsoleWindow().ToInt64()\"";
        assert_eq!(run(tmp.path(), &["-c", ask, "window"]).unwrap(), "0");
    }

    #[test]
    fn worktrees_of_a_bare_repository_still_work() {
        let tmp = tempfile::tempdir().unwrap();
        repository(&tmp.path().join("work"));
        plain(tmp.path(), &["clone", "-q", "--bare", "work", "main.git"]);
        let main = tmp.path().join("main.git");
        let add = ["worktree", "add", "-q", "-b", "side", "../side"];
        let add = in_main(&main, &add);
        let made = command("git", &main, &add).output().unwrap();
        let said = String::from_utf8_lossy(&made.stderr);
        assert!(made.status.success(), "{said}");
        let side = tmp.path().join("side");
        assert_eq!(run(&side, &["branch", "--show-current"]).unwrap(), "side");
        assert_eq!(in_main(&tmp.path().join("work"), &["status"]), ["status"]);
    }

    #[test]
    fn the_subcommand_comes_after_git_s_own_options() {
        let args = ["-c", "a.b=diff", "--git-dir=.", "-C", "x", "diff", "HEAD"];
        assert_eq!(subcommand(&args.map(OsStr::new)), 5);
        let said = command("git", ".", &args);
        let said: Vec<_> = said.get_args().map(|arg| arg.to_string_lossy()).collect();
        let at = said.iter().rposition(|arg| arg == "diff").unwrap();
        assert_eq!(said[at + 1], "--no-ext-diff");
        assert_eq!(said.last().unwrap(), "HEAD");
        assert_eq!(subcommand(&[]), 0);
        assert!(command::<&str>("git", ".", &[]).get_args().count() > 0);
    }
}

//! The project of a chat that moves: what of it goes along, and where it lands
//! on the other machine.
//!
//! Files travel as git's own objects. The unsaved changes become one commit
//! that no branch names, and the other machine lays them over the same commit
//! again, so that they are unsaved there too.

use std::fs::File;
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use openremote_core::SessionId;
use openremote_machine::git::{Links, in_main};
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;

use super::Trouble;
use super::parcel::Work;
use crate::chat_git::{self, ChatWorktree};
use crate::git_place;

/// A large project takes a while to pack and to lay out.
const LONG: Duration = Duration::from_secs(30 * 60);
/// Commits named to the other machine, which says which it has.
const TRAIL: &str = "--max-count=500";
/// Unsaved files and the like that go with a chat, at most.
pub(super) const MAX_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// Names of files left behind that the console gets to show.
const MAX_STAYS: usize = 12;
/// `read-tree` changes only files it knows to be as the index says.
const REFRESH: [&str; 3] = ["update-index", "-q", "--refresh"];

/// A repository, as the other machine can find it again.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Repo {
    /// The project's folder name.
    pub name: String,
    /// Where it was cloned from, without a password.
    pub origin: Option<String>,
    pub head: String,
    /// None: no branch is checked out.
    pub branch: Option<String>,
    /// The folder of the chat inside the repository, `/` between its parts.
    pub inside: String,
}

/// What goes along from a folder, and what does not.
#[derive(Clone, Debug, Default, Serialize)]
pub(super) struct Load {
    /// Files with unsaved changes, and files git does not know yet.
    pub changed: usize,
    pub new: usize,
    pub bytes: u64,
    /// Some of the files and folders git ignores, which stay behind.
    pub stays: Vec<String>,
    pub stays_total: usize,
    /// Folders with a repository of their own. What is in them stays too.
    pub own_git: Vec<String>,
    /// Large files that git keeps elsewhere (Git LFS).
    pub lfs: bool,
}

pub(super) struct Source {
    pub top: PathBuf,
    pub repo: Repo,
    pub trail: Vec<String>,
    pub load: Load,
}

#[derive(Default)]
struct With<'a> {
    text: Option<String>,
    input: Option<File>,
    output: Option<File>,
    env: &'a [(&'a str, &'a str)],
}

async fn git<A: AsRef<std::ffi::OsStr>>(
    dir: &Path,
    args: &[A],
    with: With<'_>,
) -> Result<String, String> {
    let cmd = openremote_machine::git::command("git", dir, args);
    let mut cmd = tokio::process::Command::from(cmd);
    let to_write = with.text.is_some();
    cmd.env("GCM_INTERACTIVE", "never")
        .env("GIT_ASKPASS", "")
        .env("LC_ALL", "C")
        // Large files are fetched there by whoever wants them, never here.
        .env("GIT_LFS_SKIP_SMUDGE", "1")
        .envs(with.env.iter().copied())
        .stdin(match with.input {
            Some(file) => Stdio::from(file),
            None if to_write => Stdio::piped(),
            None => Stdio::null(),
        })
        .stdout(with.output.map_or_else(Stdio::piped, Stdio::from))
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(openremote_harness::creation_flags());
    let mut child = cmd.spawn().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => "git is not installed on this machine".to_string(),
        _ => format!("could not run git: {e}"),
    })?;
    if let (Some(mut stdin), Some(text)) = (child.stdin.take(), with.text) {
        // Git may stop listening early; what it says then is the answer.
        tokio::spawn(async move { stdin.write_all(text.as_bytes()).await });
    }
    let said = tokio::time::timeout(LONG, child.wait_with_output())
        .await
        .map_err(|_| "git took too long and was stopped".to_string())?
        .map_err(|e| format!("git did not finish: {e}"))?;
    if said.status.success() {
        return Ok(String::from_utf8_lossy(&said.stdout).into_owned());
    }
    let why = String::from_utf8_lossy(&said.stderr).trim().to_string();
    Err(if why.is_empty() {
        format!("git exited with {}", said.status)
    } else {
        why
    })
}

async fn ask(dir: &Path, args: &[&str]) -> Result<String, String> {
    git(dir, args, With::default()).await
}

/// One line git answers with.
async fn line(dir: &Path, args: &[&str]) -> Option<String> {
    let said = ask(dir, args).await.ok()?;
    let said = said.trim();
    (!said.is_empty()).then(|| said.to_string())
}

/// Looks at the folder of a chat that is to move.
pub(super) async fn survey(folder: &Path) -> Result<Source, Trouble> {
    let place = git_place::place(folder).filter(|_| git_place::root(folder).is_some());
    let place = place.ok_or(Trouble::NoGit)?;
    let top = place.root;
    let head = line(&top, &["rev-parse", "--verify", "-q", "HEAD"]).await;
    let head = head.ok_or(Trouble::NoCommit)?;
    if let Some(what) = chat_git::in_progress(&top).await? {
        return Err(Trouble::Unfinished(what));
    }
    let load = load(&top).await?;
    let trail = ask(&top, &["rev-list", TRAIL, "HEAD"]).await?;
    let origin = line(&top, &["remote", "get-url", "origin"]).await;
    let inside = folder.strip_prefix(&top).unwrap_or(Path::new(""));
    let inside: Vec<_> = inside.iter().map(|part| part.to_string_lossy()).collect();
    let named = place.main.file_name().or(top.file_name());
    Ok(Source {
        repo: Repo {
            name: named.map_or_else(String::new, |name| name.to_string_lossy().into_owned()),
            origin: origin.map(|url| without_password(&url)),
            head,
            branch: place.branch,
            inside: inside.join("/"),
        },
        trail: trail.lines().map(str::to_string).collect(),
        load,
        top,
    })
}

/// The commit a worker starts from, and what of the project stays behind.
pub(super) struct Glance {
    pub top: PathBuf,
    pub repo: Repo,
    pub trail: Vec<String>,
    pub uncommitted: usize,
    pub lfs: bool,
}

/// Looks at the folder of a chat that starts a worker elsewhere. Only commits
/// go along: `base`, or the one it is at.
pub(super) async fn glance(folder: &Path, base: Option<&str>) -> Result<Glance, Trouble> {
    let place = git_place::place(folder).filter(|_| git_place::root(folder).is_some());
    let place = place.ok_or_else(|| {
        Trouble::Failed(
            "This folder is not in a Git repository, so its files cannot go to another machine. Start the worker here."
                .into(),
        )
    })?;
    let top = place.root;
    let commit = format!("{}^{{commit}}", base.unwrap_or("HEAD"));
    let head = line(&top, &["rev-parse", "--verify", "-q", &commit]).await;
    let head = head.ok_or_else(|| {
        Trouble::Failed(match base {
            Some(base) => format!("There is no commit or branch \"{base}\" in this repository."),
            None => "This repository has no commit yet, and only commits go to another machine. Commit first.".into(),
        })
    })?;
    let status = ["--no-optional-locks", "status", "--porcelain"];
    let uncommitted = ask(&top, &status).await?.lines().count();
    let trail = ask(&top, &["rev-list", TRAIL, &head]).await?;
    let origin = line(&top, &["remote", "get-url", "origin"]).await;
    let inside = folder.strip_prefix(&top).unwrap_or(Path::new(""));
    let inside: Vec<_> = inside.iter().map(|part| part.to_string_lossy()).collect();
    let named = place.main.file_name().or(top.file_name());
    Ok(Glance {
        repo: Repo {
            name: named.map_or_else(String::new, |name| name.to_string_lossy().into_owned()),
            origin: origin.map(|url| without_password(&url)),
            head,
            branch: place.branch,
            inside: inside.join("/"),
        },
        trail: trail.lines().map(str::to_string).collect(),
        uncommitted,
        lfs: uses_lfs(&top, &["ls-files", "--", ":(attr:filter=lfs)"], None).await,
        top,
    })
}

/// An address without the password in it. A user name in front of a server's
/// is part of an SSH address and stays; a web address may hold a token there.
pub(super) fn without_password(url: &str) -> String {
    let Some((scheme, rest)) = url.trim().split_once("://") else {
        return url.trim().to_string();
    };
    let host = rest.split('/').next().unwrap_or_default();
    let Some((who, _)) = host.rsplit_once('@') else {
        return format!("{scheme}://{rest}");
    };
    let after = &rest[who.len() + 1..];
    match who.split(':').next() {
        Some(user) if !scheme.to_ascii_lowercase().starts_with("http") => {
            format!("{scheme}://{user}@{after}")
        }
        _ => format!("{scheme}://{after}"),
    }
}

/// The parts of `git status` that say what goes and what stays.
async fn load(top: &Path) -> Result<Load, Trouble> {
    let raw = ask(
        top,
        &[
            "--no-optional-locks",
            "status",
            "--porcelain=v2",
            "-z",
            "--untracked-files=all",
            "--ignored=matching",
        ],
    )
    .await?;
    let mut load = Load::default();
    let mut large = Vec::new();
    let mut entries = raw.split('\0');
    while let Some(entry) = entries.next() {
        // The path is what is left after so many words.
        let (words, new) = match entry.as_bytes().first() {
            Some(b'1') => (8, false),
            Some(b'2') => {
                entries.next();
                (9, false)
            }
            Some(b'?') => (1, true),
            Some(b'!') => {
                load.stays_total += 1;
                load.stays.push(entry[2..].to_string());
                continue;
            }
            Some(b'u') => return Err(Trouble::Unfinished("a merge")),
            _ => continue,
        };
        let Some(path) = entry.splitn(words + 1, ' ').nth(words) else {
            continue;
        };
        if new && path.ends_with('/') {
            load.own_git.push(path.trim_end_matches('/').to_string());
            continue;
        }
        if new {
            load.new += 1;
        } else {
            load.changed += 1;
        }
        load.bytes += top.join(path).symlink_metadata().map_or(0, |m| m.len());
        large.push(path.to_string());
    }
    if load.bytes > MAX_BYTES {
        return Err(Trouble::TooBig);
    }
    let listed = Links::read(top, &ask(top, Links::LIST).await?)?;
    let inside = listed.filled(top).into_iter().map(str::to_string);
    load.own_git.extend(inside);
    load.own_git.truncate(MAX_STAYS);
    // A file of settings matters more than a folder that is built again.
    load.stays
        .sort_by_key(|name| (name.ends_with('/'), name.clone()));
    load.stays.truncate(MAX_STAYS);
    load.lfs = uses_lfs(top, &["ls-files", "--", ":(attr:filter=lfs)"], None).await;
    if load.lfs && !large.is_empty() {
        let attributes = ["check-attr", "-z", "--stdin", "filter"];
        if uses_lfs(top, &attributes, Some(large.join("\0"))).await {
            return Err(Trouble::Lfs);
        }
    }
    Ok(load)
}

/// Whether git names a file kept with Git LFS, among those it is asked about.
async fn uses_lfs(top: &Path, args: &[&str], paths: Option<String>) -> bool {
    let asked = paths.is_some();
    let with = With {
        text: paths,
        ..With::default()
    };
    git(top, args, with).await.is_ok_and(|said| {
        if asked {
            said.split('\0').any(|word| word == "lfs")
        } else {
            !said.is_empty()
        }
    })
}

/// How many commits the other machine does not have. All of them are, when it
/// has none.
pub(super) async fn commits(top: &Path, have: Option<&str>) -> usize {
    let not = have.map(|sha| format!("^{sha}"));
    let mut args = vec!["rev-list", "--count", "HEAD"];
    args.extend(not.as_deref());
    let count = line(top, &args).await;
    count.and_then(|n| n.parse().ok()).unwrap_or(0)
}

/// Makes the unsaved changes a commit of their own. None: there are none.
pub(super) async fn changes(
    data_dir: &Path,
    top: &Path,
    head: &str,
) -> Result<Option<String>, String> {
    let tree = chat_git::tree_of(data_dir, top).await?;
    let had = line(top, &["rev-parse", &format!("{head}^{{tree}}")]).await;
    if had.as_deref() == Some(&tree) {
        return Ok(None);
    }
    // Always the same commit for the same files.
    let who = [
        ("GIT_AUTHOR_NAME", "RMA"),
        ("GIT_AUTHOR_EMAIL", "rma@localhost"),
        ("GIT_AUTHOR_DATE", "@0 +0000"),
        ("GIT_COMMITTER_NAME", "RMA"),
        ("GIT_COMMITTER_EMAIL", "rma@localhost"),
        ("GIT_COMMITTER_DATE", "@0 +0000"),
    ];
    let with = With {
        env: &who,
        ..With::default()
    };
    let args = ["commit-tree", "-p", head, "-m", "Unsaved changes", &tree];
    Ok(Some(git(top, &args, with).await?.trim().to_string()))
}

/// Adds the commits the other machine lacks to the end of `out`.
pub(super) async fn pack(top: &Path, work: &Work, out: File) -> Result<(), Trouble> {
    if work.have.is_none()
        && line(top, &["rev-parse", "--is-shallow-repository"])
            .await
            .as_deref()
            == Some("true")
    {
        return Err(Trouble::Shallow);
    }
    let tip = work.changes.as_ref().unwrap_or(&work.repo.head);
    let mut wanted = format!("{tip}\n");
    if let Some(have) = &work.have {
        wanted.push_str(&format!("^{have}\n"));
    }
    Ok(write_pack(top, wanted, out).await?)
}

async fn write_pack(top: &Path, wanted: String, out: File) -> Result<(), String> {
    let args = [
        "pack-objects",
        "--revs",
        "--stdout",
        "--thin",
        "--delta-base-offset",
        "-q",
    ];
    let with = With {
        text: Some(wanted),
        output: Some(out),
        ..With::default()
    };
    git(top, &args, with).await?;
    Ok(())
}

// ---- The other machine ----

/// Where a project goes on a machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum How {
    /// The project's own folder, which is just as the other one was.
    Folder,
    /// A worktree beside it: the folder there is left as it is.
    Worktree,
    /// A new folder: the project is not there yet.
    New,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Lands {
    pub how: How,
    /// The project's folder there.
    pub folder: PathBuf,
    /// The newest commit it has already.
    pub have: Option<String>,
}

/// The first of `trail` that each of `folders` has, and the folder that has
/// the newest.
async fn known(folders: &[PathBuf], trail: &[String]) -> Option<(PathBuf, usize)> {
    let mut best: Option<(PathBuf, usize)> = None;
    for main in folders {
        let with = With {
            text: Some(trail.join("\n") + "\n"),
            ..With::default()
        };
        let args = in_main(main, &["cat-file", "--batch-check=%(objecttype)"]);
        let Ok(said) = git(main, &args, with).await else {
            continue;
        };
        let at = said.lines().position(|line| line == "commit");
        if let Some(at) = at {
            if best.as_ref().is_none_or(|(_, newest)| at < *newest) {
                best = Some((main.clone(), at));
            }
        }
    }
    best
}

/// Finds the project among this machine's `folders`, or a place for it in
/// `home`. `busy` says whether a chat works in a folder now.
pub(super) async fn find(
    repo: &Repo,
    trail: &[String],
    folders: Vec<PathBuf>,
    home: &Path,
    busy: impl Fn(&Path) -> bool,
) -> Result<Lands, String> {
    let name = folder_name(&repo.name);
    let mut mains: Vec<PathBuf> = Vec::new();
    for folder in folders.into_iter().chain([home.join(&name)]) {
        let place = git_place::place(&folder).filter(|_| git_place::root(&folder).is_some());
        if let Some(main) = place.map(|place| place.main) {
            if !mains.contains(&main) {
                mains.push(main);
            }
        }
    }
    if let Some((main, at)) = known(&mains, trail).await {
        let same = !busy(&main) && is_like(&main, repo).await;
        return Ok(Lands {
            how: if same { How::Folder } else { How::Worktree },
            folder: main,
            have: trail.get(at).cloned(),
        });
    }
    let taken = |path: &Path| path.symlink_metadata().is_ok();
    let folder = (1..1000)
        .map(|n| match n {
            1 => home.join(&name),
            n => home.join(format!("{name}-{n}")),
        })
        .find(|path| !taken(path));
    Ok(Lands {
        how: How::New,
        folder: folder.ok_or("no free folder name is left there")?,
        have: None,
    })
}

/// All that is not as committed, whatever the repository's settings hide.
const STATUS: [&str; 4] = [
    "--no-optional-locks",
    "status",
    "--porcelain",
    "--untracked-files=all",
];

/// Whether `main` is at the same commit and branch, with nothing unsaved.
async fn is_like(main: &Path, repo: &Repo) -> bool {
    let at = git_place::place(main);
    repo.branch.is_some()
        && at.is_some_and(|at| at.branch == repo.branch && !at.worktree)
        && line(main, &["rev-parse", "HEAD"]).await.as_deref() == Some(&repo.head)
        && ask(main, &STATUS).await.is_ok_and(|said| said.is_empty())
        // Files git was told not to look at may have been changed.
        && ask(main, &["ls-files", "-v"])
            .await
            .is_ok_and(|said| said.lines().all(|line| line.starts_with("H ")))
        && matches!(chat_git::in_progress(main).await, Ok(None))
}

/// A folder name from another machine, made safe to use here.
pub(super) fn folder_name(raw: &str) -> String {
    let name: String = raw
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            c if c.is_control() => '-',
            c => c,
        })
        .take(80)
        .collect();
    let name = name.trim_matches(['.', ' ']);
    let device = ["con", "prn", "aux", "nul"].contains(&name.to_ascii_lowercase().as_str());
    if name.is_empty() || device {
        "project".into()
    } else {
        name.into()
    }
}

/// What was put on this machine for a chat, and how to take it back.
#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Laid {
    pub how: How,
    /// The top of the chat's working files.
    pub top: PathBuf,
    pub record: Option<ChatWorktree>,
    /// The commit it is at.
    head: String,
    /// The unsaved changes laid over it.
    changes: Option<String>,
}

pub(super) struct Placed {
    /// The folder the chat works in.
    pub start: PathBuf,
    pub branch: Option<String>,
    pub laid: Laid,
}

fn is_sha(text: &str) -> bool {
    crate::snapshots::is_valid_sha(text)
}

/// Takes in the commits and lays out the files. `begun` is told what is there
/// to take back before anything more is done.
pub(super) async fn place(
    data_dir: &Path,
    work: &Work,
    lands: Lands,
    commits: File,
    begun: impl Fn(&Laid) -> Result<(), String>,
) -> Result<Placed, String> {
    let shas = [Some(&work.repo.head), work.changes.as_ref()];
    if shas.into_iter().flatten().any(|sha| !is_sha(sha)) {
        return Err("the parcel names no commit".into());
    }
    let branch = work.repo.branch.as_deref();
    let branch = branch.and_then(|name| chat_git::valid_branch(name).ok());
    let folder = lands.folder;
    let mut laid = Laid {
        how: lands.how,
        top: folder.clone(),
        record: None,
        head: work.repo.head.clone(),
        changes: work.changes.clone(),
    };
    let branch = if laid.how == How::New {
        // One that appeared here since is somebody else's.
        make_folder(&folder)?;
        let made = async {
            begun(&laid)?;
            fill(&folder, work, branch, commits).await
        };
        match made.await {
            Ok(branch) => Some(branch),
            Err(why) => {
                laid.take_back().await;
                return Err(why);
            }
        }
    } else {
        take_in(&folder, work, commits).await?;
        if laid.how == How::Folder && in_the_way(&folder, work).await? {
            laid.how = How::Worktree;
        }
        if laid.how == How::Folder {
            begun(&laid)?;
            branch
        } else {
            let record = in_worktree(data_dir, &folder, work, branch).await?;
            laid.top.clone_from(&record.path);
            let branch = record.branch.clone();
            laid.record = Some(record);
            if let Err(why) = begun(&laid) {
                laid.take_back().await;
                return Err(why);
            }
            Some(branch)
        }
    };
    if let Err(why) = lay_over(&laid).await {
        laid.take_back().await;
        return Err(format!("the unsaved changes do not fit there: {why}"));
    }
    let inside = Path::new(&work.repo.inside);
    let plain = inside
        .components()
        .all(|c| matches!(c, Component::Normal(_)));
    let own = laid.top.join(inside);
    let start = if plain && !work.repo.inside.is_empty() && own.is_dir() {
        own
    } else {
        laid.top.clone()
    };
    Ok(Placed {
        start,
        branch,
        laid,
    })
}

/// Takes in the commits of a worker's project, and leaves the files that are
/// here as they are. The project's main folder, and what was made for it.
pub(super) async fn ready(
    work: &Work,
    lands: Lands,
    commits: File,
    begun: impl Fn(&Laid) -> Result<(), String>,
) -> Result<(PathBuf, Option<Laid>), String> {
    if !is_sha(&work.repo.head) || work.changes.is_some() {
        return Err("the parcel names no commit".into());
    }
    let folder = lands.folder;
    if lands.how != How::New {
        take_in(&folder, work, commits).await?;
        return Ok((folder, None));
    }
    let branch = work.repo.branch.as_deref();
    let branch = branch.and_then(|name| chat_git::valid_branch(name).ok());
    let laid = Laid {
        how: How::New,
        top: folder.clone(),
        record: None,
        head: work.repo.head.clone(),
        changes: None,
    };
    make_folder(&folder)?;
    let made = async {
        begun(&laid)?;
        fill(&folder, work, branch, commits).await
    };
    if let Err(why) = made.await {
        laid.take_back().await;
        return Err(why);
    }
    Ok((folder, Some(laid)))
}

impl Repo {
    /// The folder of the chat inside the repository, if it is one.
    pub fn inside(&self) -> PathBuf {
        let inside = Path::new(&self.inside);
        let mut parts = inside.components();
        if parts.all(|part| matches!(part, Component::Normal(_))) {
            inside.to_path_buf()
        } else {
            PathBuf::new()
        }
    }
}

// ---- A worker's work, on its way back ----

/// Where a worker is: its commit, and one on top for what it did not commit.
pub(super) async fn tip(data_dir: &Path, top: &Path) -> Result<(String, Option<String>), String> {
    let head = line(top, &["rev-parse", "--verify", "-q", "HEAD"]).await;
    let head = head.ok_or("its worktree is at no commit")?;
    let changes = changes(data_dir, top, &head).await?;
    Ok((head, changes))
}

/// Writes the commits up to `tip` that are not in `have` to `out`.
pub(super) async fn pack_since(
    top: &Path,
    tip: &str,
    have: &[String],
    out: File,
) -> Result<(), String> {
    let mut wanted = format!("{tip}\n");
    for sha in have.iter().filter(|sha| is_sha(sha)) {
        // One that was tidied away here cannot be left out.
        let commit = format!("{sha}^{{commit}}");
        if ask(top, &["cat-file", "-e", &commit]).await.is_ok() {
            wanted.push_str(&format!("^{sha}\n"));
        }
    }
    write_pack(top, wanted, out).await
}

fn kept_as(worker: &SessionId) -> String {
    format!("refs/rma/workers/{worker}")
}

/// The commit a worker's work was at when it last came here.
pub(super) async fn last_brought(main: &Path, worker: &SessionId) -> Option<String> {
    let args = ["rev-parse", "--verify", "-q", &kept_as(worker)];
    let said = git(main, &in_main(main, &args), With::default()).await;
    said.ok()
        .map(|sha| sha.trim().to_string())
        .filter(|sha| is_sha(sha))
}

/// Takes in a worker's commits up to `tip`, and puts them on `branch` unless
/// that is somebody else's here. What to look at, and whether it is a branch.
pub(super) async fn bring_in(
    main: &Path,
    worker: &SessionId,
    tip: &str,
    branch: Option<&str>,
    commits: Option<File>,
) -> Result<(String, bool), String> {
    if !is_sha(tip) {
        return Err("it named no commit".into());
    }
    let run = async |args: &[&str]| git(main, &in_main(main, args), With::default()).await;
    if let Some(commits) = commits {
        let with = With {
            input: Some(commits),
            ..With::default()
        };
        let args = in_main(main, &["index-pack", "--stdin", "--fix-thin"]);
        git(main, &args, with).await?;
    }
    run(&["rev-list", "--objects", "--quiet", tip, "--not", "--all"])
        .await
        .map_err(|_| "some of its commits did not come along".to_string())?;
    let before = last_brought(main, worker).await;
    let kept = kept_as(worker);
    run(&["update-ref", &kept, tip]).await?;
    let Some(branch) = branch.and_then(|name| chat_git::valid_branch(name).ok()) else {
        return Ok((kept, false));
    };
    let full = format!("refs/heads/{branch}");
    let at = run(&["rev-parse", "--verify", "-q", &full]).await.ok();
    let at = at.map(|sha| sha.trim().to_string());
    if at.as_deref() == Some(tip) {
        return Ok((branch, true));
    }
    let nothing = "0".repeat(tip.len());
    let ours = match &at {
        None => Some(nothing.as_str()),
        // Where RMA put it, and nobody has it checked out.
        Some(at) if before.as_ref() == Some(at) => {
            let used = run(&["worktree", "list", "--porcelain"]).await?;
            let used = used.lines().any(|l| l == format!("branch {full}"));
            (!used).then_some(at.as_str())
        }
        Some(_) => None,
    };
    let Some(was) = ours else {
        return Ok((kept, false));
    };
    match run(&["update-ref", &full, tip, was]).await {
        Ok(_) => Ok((branch, true)),
        Err(_) => Ok((kept, false)),
    }
}

/// Lets go of the work of a worker that is gone, if a branch has it.
pub(super) async fn let_go(main: &Path, worker: &SessionId) {
    let Some(tip) = last_brought(main, worker).await else {
        return;
    };
    let run = async |args: &[&str]| git(main, &in_main(main, args), With::default()).await;
    let args = [
        "for-each-ref",
        "--count=1",
        "--contains",
        &tip,
        "refs/heads",
    ];
    if run(&args).await.is_ok_and(|on| !on.trim().is_empty()) {
        let _ = run(&["update-ref", "-d", &kept_as(worker), &tip]).await;
    }
}

/// Whether a file that the changes add is there already. Git ignores it
/// there, or it would have said so, and would write over it.
async fn in_the_way(top: &Path, work: &Work) -> Result<bool, String> {
    let Some(changes) = &work.changes else {
        return Ok(false);
    };
    let args = [
        "diff-tree",
        "-r",
        "-z",
        "--no-renames",
        "--name-only",
        "--diff-filter=A",
        "HEAD",
        changes,
    ];
    let added = ask(top, &args).await?;
    let taken = |name: &str| {
        Path::new(name).ancestors().any(|part| {
            let there = top.join(part).symlink_metadata();
            // Folders on the way to it may be there, and only folders.
            there.is_ok_and(|there| part == Path::new(name) || !there.is_dir())
        })
    };
    Ok(added
        .split('\0')
        .any(|name| !name.is_empty() && taken(name)))
}

/// The unsaved changes, unsaved again.
async fn lay_over(laid: &Laid) -> Result<(), String> {
    if let Some(changes) = &laid.changes {
        let _ = ask(&laid.top, &REFRESH).await;
        ask(&laid.top, &["read-tree", "-m", "-u", "HEAD", changes]).await?;
        ask(&laid.top, &["reset", "-q"]).await?;
    }
    Ok(())
}

async fn take_in(repo: &Path, work: &Work, commits: File) -> Result<(), String> {
    if work.packed {
        let with = With {
            input: Some(commits),
            ..With::default()
        };
        let args = in_main(repo, &["index-pack", "--stdin", "--fix-thin"]);
        git(repo, &args, with).await?;
    }
    for sha in [Some(&work.repo.head), work.changes.as_ref()]
        .into_iter()
        .flatten()
    {
        let full = format!("{sha}^{{tree}}");
        let there = in_main(repo, &["cat-file", "-e", &full]);
        git(repo, &there, With::default())
            .await
            .map_err(|_| "a commit is missing from the parcel".to_string())?;
    }
    Ok(())
}

fn make_folder(folder: &Path) -> Result<(), String> {
    let could_not = |e| format!("could not make {}: {e}", folder.display());
    if let Some(parent) = folder.parent() {
        std::fs::create_dir_all(parent).map_err(could_not)?;
    }
    std::fs::create_dir(folder).map_err(could_not)
}

/// Puts the project in its new folder. The branch it is on.
async fn fill(
    folder: &Path,
    work: &Work,
    branch: Option<String>,
    commits: File,
) -> Result<String, String> {
    let branch = branch.unwrap_or_else(chat_git::chat_branch);
    if work.repo.head.len() == 64 {
        ask(folder, &["init", "-q", "--object-format=sha256"]).await?;
    } else {
        ask(folder, &["init", "-q"]).await?;
    }
    take_in(folder, work, commits).await?;
    let full = format!("refs/heads/{branch}");
    ask(folder, &["symbolic-ref", "HEAD", &full]).await?;
    ask(folder, &["update-ref", &full, &work.repo.head]).await?;
    ask(folder, &["reset", "-q", "--hard"]).await?;
    let origin = work.repo.origin.as_deref().map(without_password);
    // A path only means something on the machine it is on.
    if let Some(url) = origin.filter(|url| is_address(url)) {
        ask(folder, &["remote", "add", "origin", &url]).await?;
    }
    Ok(branch)
}

/// Whether a remote is somewhere any machine can reach.
pub(super) fn is_address(url: &str) -> bool {
    let schemes = ["https://", "http://", "ssh://", "git://"];
    let lower = url.to_ascii_lowercase();
    let scp = url.split_once(':').is_some_and(|(host, path)| {
        // `C:\project` is a drive, `ext::sh` a program.
        host.len() > 1
            && !path.starts_with(':')
            && !host.contains(['/', '\\'])
            && !url.contains("://")
    });
    !url.starts_with('-') && (scp || schemes.iter().any(|scheme| lower.starts_with(scheme)))
}

async fn in_worktree(
    data_dir: &Path,
    main: &Path,
    work: &Work,
    wanted: Option<String>,
) -> Result<ChatWorktree, String> {
    let head = &work.repo.head;
    let (path, branch) = chat_git::add_worktree(data_dir, main, head, wanted.as_deref()).await?;
    let base = work.base_sha.as_ref().or(work.have.as_ref());
    let base = base.filter(|sha| is_sha(sha)).unwrap_or(head);
    let there = git_place::place(main).and_then(|place| place.branch);
    Ok(ChatWorktree {
        path,
        branch,
        base_sha: base.clone(),
        base_branch: work.base_branch.clone().or(there),
        repo: main.to_path_buf(),
        origin: main.to_path_buf(),
        created_at: openremote_core::now_ms(),
    })
}

impl Laid {
    /// Leaves this machine as it was before.
    pub async fn take_back(&self) {
        match self.how {
            How::New => {
                let _ = std::fs::remove_dir_all(&self.top);
            }
            How::Worktree => {
                if let Some(made) = &self.record {
                    let path = made.path.to_string_lossy().into_owned();
                    for args in [
                        &["worktree", "remove", "--force", &path][..],
                        &["branch", "-q", "-D", &made.branch],
                    ] {
                        let args = in_main(&made.repo, args);
                        let _ = git(&made.repo, &args, With::default()).await;
                    }
                }
            }
            How::Folder => self.clean().await,
        }
    }

    /// The same after a restart. Somebody may have found the new folder or
    /// worktree meanwhile and committed in it. Then it is theirs.
    pub async fn take_back_later(&self) {
        let at = line(&self.top, &["rev-parse", "--verify", "-q", "HEAD"]).await;
        if at.is_none_or(|at| at == self.head) {
            self.take_back().await;
        }
    }

    /// Takes the unsaved changes out again, and nothing else.
    async fn clean(&self) {
        let Some(changes) = &self.changes else {
            return;
        };
        for args in [
            &["read-tree", changes][..],
            &REFRESH,
            &["read-tree", "-m", "-u", changes, "HEAD"],
        ] {
            if let Err(why) = ask(&self.top, args).await {
                eprintln!(
                    "taking a chat's changes out of {}: {why}",
                    self.top.display()
                );
            }
        }
    }
}

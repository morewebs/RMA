//! OpenProject, Read, Glob, Grep, Write and Edit.

mod disk;
mod edit;
pub mod manage;
mod native;
mod near;
mod picture;
mod read;
mod search;
mod state;
#[cfg(test)]
mod tests;
mod text;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};

pub(crate) use disk::{Fence, Stop, StopOnDrop, key, real};
pub(crate) use search::Walk;

use crate::args::Args;
use crate::paths::{resolve, show};
use crate::project;
use crate::result::{CallCtx, Outcome};
use crate::{Access, FileChange, UndoError};
use search::Shared;
pub(crate) use state::hash;
use state::{Seen, State};

/// Longer than any search, shorter than a client waits.
const TIME: Duration = Duration::from_secs(40);
const FILE: &[&str] = &["file_path", "path", "file", "filename", "filePath"];
const CONTENT: &[&str] = &["content", "contents", "text", "file_text"];

/// OpenProject, Read, Glob, Grep, Write and Edit, with what each agent has
/// read and one lock per file. Cheap to clone.
#[derive(Clone)]
pub(crate) struct FileTools {
    inner: Arc<Inner>,
}

struct Inner {
    private_dirs: Vec<PathBuf>,
    allowed: PathBuf,
    state: State,
}

/// A result, and the folder whose project rules belong with it.
struct Done {
    outcome: Outcome,
    folder: Option<PathBuf>,
}

/// Runs file work off the async threads. `None` when it takes too long. When
/// the caller goes away, `stop` is set and the work ends early.
async fn blocking<T: Send + 'static>(
    limit: Duration,
    work: impl FnOnce(&Stop) -> T + Send + 'static,
) -> Result<Option<T>, String> {
    let stop = Stop::default();
    let _guard = StopOnDrop(stop.clone());
    match tokio::time::timeout(limit, tokio::task::spawn_blocking(move || work(&stop))).await {
        Ok(Ok(done)) => Ok(Some(done)),
        Ok(Err(_)) => Err("Something went wrong inside this tool. Try another way.".into()),
        Err(_) => Ok(None),
    }
}

/// [`blocking`], where taking too long is a failure.
async fn within<T: Send + 'static>(
    path: &Path,
    work: impl FnOnce(&Stop) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    blocking(TIME, work).await?.unwrap_or_else(|| {
        Err(format!(
            "The disk that holds {} did not answer in {} seconds.",
            show(path),
            TIME.as_secs()
        ))
    })
}

impl FileTools {
    /// `allowed` is the engine's own folder, readable inside `private_dirs`.
    pub fn new(private_dirs: Vec<PathBuf>, allowed: PathBuf) -> Self {
        Self {
            inner: Arc::new(Inner {
                private_dirs,
                allowed,
                state: State::default(),
            }),
        }
    }

    /// Whether this module has a tool of that name (exact, case-sensitive).
    pub fn has(tool: &str) -> bool {
        matches!(
            tool,
            "OpenProject" | "Read" | "Glob" | "Grep" | "Write" | "Edit"
        )
    }

    /// MCP listings for the file tools this level allows, in catalog order.
    pub fn listings(start_in: &Path, access: Access) -> Vec<Value> {
        listings(&show(start_in), access)
    }

    /// The path a call is about, for the owner's list. Never fails.
    pub fn summary(tool: &str, args: &Value, start_in: &Path) -> (String, Option<PathBuf>) {
        let given = Args::new(args);
        let place = |names: &[&str]| -> (String, PathBuf) {
            let raw = given.text(names).filter(|raw| !raw.trim().is_empty());
            match raw.as_deref().map(|raw| resolve(raw, start_in)) {
                None => (show(start_in), start_in.to_path_buf()),
                Some(Ok(path)) => (show(&path), path),
                Some(Err(_)) => (raw.unwrap_or_default(), start_in.to_path_buf()),
            }
        };
        match tool {
            "Glob" | "Grep" => {
                let pattern = given
                    .text(&["pattern", "glob", "regex", "query"])
                    .unwrap_or_default();
                let (shown, path) = place(search::PLACE);
                (format!("{pattern} in {shown}"), Some(path))
            }
            "OpenProject" => {
                let (shown, path) = place(PROJECT);
                (shown, Some(path))
            }
            _ if given.text(FILE).is_none() => (String::new(), None),
            _ => {
                let (shown, path) = place(FILE);
                (shown, Some(path))
            }
        }
    }

    pub async fn run(&self, ctx: &CallCtx, tool: &str, args: &Value) -> Outcome {
        let done = match tool {
            "OpenProject" => self.open_project(ctx, args).await,
            "Read" => self.read(ctx, args).await,
            "Glob" => self.glob(ctx, args).await,
            "Grep" => self.grep(ctx, args).await,
            "Write" => self.write(ctx, args).await,
            "Edit" => self.edit(ctx, args).await,
            _ => Err(format!("There is no tool named {tool}.")),
        };
        match done {
            Err(why) => Outcome::fail(why),
            Ok(mut done) => {
                if let Some(folder) = done.folder {
                    if let Some(rules) = self.rules_for(&ctx.client_id, &folder).await {
                        done.outcome.push_text(rules);
                    }
                }
                done.outcome
            }
        }
    }

    /// Project rules this agent has not been shown for the project that holds
    /// `folder`, once every 30 minutes; for commands run there.
    pub async fn rules_for(&self, agent_id: &str, folder: &Path) -> Option<String> {
        let (tools, agent, folder) = (self.clone(), agent_id.to_string(), folder.to_path_buf());
        let found = blocking(Duration::from_secs(5), move |stop| {
            let folder = real(&folder);
            let root = project::root_of(&folder)?;
            let state = &tools.inner.state;
            let rules = project::rules(&root, &folder, &tools.fence(), |key| {
                !stop.is_set() && state.claim_rules(&agent, key)
            });
            project::render_rules(&rules, &folder)
        });
        found.await.ok().flatten().flatten()
    }

    pub async fn undo(
        &self,
        path: &Path,
        before: Option<&[u8]>,
        after: &[u8],
    ) -> Result<(), UndoError> {
        let path = path.to_path_buf();
        let (before, after) = (before.map(<[u8]>::to_vec), after.to_vec());
        let broken = |error: tokio::task::JoinError| UndoError::Io(std::io::Error::other(error));
        let place = tokio::task::spawn_blocking(move || real(&path))
            .await
            .map_err(broken)?;
        let lock = self.inner.state.lock(&key(&place)).await;
        let work = tokio::task::spawn_blocking(move || {
            let _lock = lock;
            match fs::read(&place) {
                Ok(now) if now == after => {}
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                    return Err(UndoError::Io(error));
                }
                _ => return Err(UndoError::ChangedSince),
            }
            match before {
                Some(before) => disk::write(&place, &before)?,
                None => fs::remove_file(&place)?,
            }
            Ok(())
        });
        work.await.map_err(broken)?
    }

    fn fence(&self) -> Fence {
        Fence::new(&self.inner.private_dirs, &self.inner.allowed)
    }

    async fn open_project(&self, ctx: &CallCtx, args: &Value) -> Result<Done, String> {
        let raw = Args::new(args)
            .text(PROJECT)
            .filter(|raw| !raw.trim().is_empty());
        let path = match raw {
            Some(raw) => resolve(&raw, &ctx.start_in)?,
            None => ctx.start_in.clone(),
        };
        let fence = self.fence();
        let (named, within_fence) = (path.clone(), fence.clone());
        let folder = within(&path, move |stop| {
            let place = within_fence.open(&named)?;
            match fs::metadata(&place) {
                Ok(meta) if meta.is_dir() => Ok(place),
                Ok(_) => {
                    let parent = place.parent().unwrap_or(&place).to_path_buf();
                    let folder = project::root_of(&parent).unwrap_or(parent);
                    if within_fence.hides(&folder) {
                        return Err(format!("{} is not in a project.", show(&named)));
                    }
                    Ok(folder)
                }
                Err(_) => Err(near::missing(&named, &within_fence, stop)),
            }
        })
        .await?;
        let stop = Stop::default();
        let _guard = StopOnDrop(stop.clone());
        let about = project::overview(&folder, &fence, &stop).await;
        let (tools, agent) = (self.clone(), ctx.client_id.clone());
        let rules = within(&path, move |_| {
            let root = project::root_of(&folder).unwrap_or_else(|| folder.clone());
            let rules = project::rules(&root, &folder, &fence, |key| {
                tools.inner.state.showed_rules(&agent, key);
                true
            });
            Ok(project::render_rules(&rules, &folder))
        })
        .await?;
        let text = match rules {
            Some(rules) => format!("{about}\n{rules}"),
            None => about,
        };
        Ok(Done {
            outcome: Outcome::text(text),
            folder: None,
        })
    }

    async fn read(&self, ctx: &CallCtx, args: &Value) -> Result<Done, String> {
        let given = Args::new(args);
        let path = resolve(&given.need_text(FILE)?, &ctx.start_in)?;
        let number = |names: &[&str]| -> Result<Option<usize>, String> {
            Ok(given
                .number(names)?
                .map(|n| usize::try_from(n).unwrap_or(usize::MAX)))
        };
        let window = read::Window {
            offset: number(&["offset", "start_line"])?,
            limit: number(&["limit"])?.filter(|limit| *limit > 0),
        };
        let (tools, agent, named) = (self.clone(), ctx.client_id.clone(), path.clone());
        let page = within(&path, move |stop| {
            let fence = tools.fence();
            let place = fence.open(&named)?;
            let page = read::read(&named, &place, &window, &fence, stop)?;
            if let Some(hash) = page.saw {
                let key = key(&place);
                tools.inner.state.saw(&agent, &key, hash);
                // A rules file that was read need not be attached as well.
                if window.offset.is_none() && window.limit.is_none() {
                    let state = &tools.inner.state;
                    state.showed_rules(&agent, &key);
                    if let Some(words) = &page.words {
                        state.showed_rules(&agent, words);
                    }
                }
            }
            Ok(page)
        })
        .await?;
        let outcome = Outcome {
            content: page.content,
            ..Outcome::default()
        };
        Ok(Done {
            outcome,
            folder: Some(page.folder),
        })
    }

    async fn glob(&self, ctx: &CallCtx, args: &Value) -> Result<Done, String> {
        let glob = search::Glob::new(args, &ctx.start_in)?;
        let folder = self.search_place(&glob.folder, false).await?;
        let found = Shared::<search::GlobFound>::default();
        let (tools, job, into) = (self.clone(), glob.clone(), found.clone());
        // Out of time leaves `found` marked as partial.
        let work = blocking(search::TIME + Duration::from_secs(5), move |stop| {
            job.run(&tools.fence(), stop, &into);
        });
        work.await?;
        Ok(Done {
            outcome: Outcome::text(glob.answer(&found)),
            folder: Some(folder),
        })
    }

    async fn grep(&self, ctx: &CallCtx, args: &Value) -> Result<Done, String> {
        let grep = search::Grep::new(args, &ctx.start_in)?;
        let folder = self.search_place(&grep.path, true).await?;
        let found = Shared::<search::GrepFound>::default();
        let (tools, job, into) = (self.clone(), grep.clone(), found.clone());
        let work = blocking(search::TIME + Duration::from_secs(5), move |stop| {
            job.run(&tools.fence(), stop, &into)
        });
        work.await?.unwrap_or(Ok(()))?;
        Ok(Done {
            outcome: Outcome::text(grep.answer(&found)),
            folder: Some(folder),
        })
    }

    /// Checks where a search begins, and gives the folder its rules are for.
    async fn search_place(&self, path: &Path, file_too: bool) -> Result<PathBuf, String> {
        let (fence, named) = (self.fence(), path.to_path_buf());
        within(path, move |stop| {
            let place = fence.open(&named)?;
            match fs::metadata(&place) {
                Ok(meta) if meta.is_dir() => Ok(place),
                Ok(_) if file_too => Ok(place.parent().unwrap_or(&place).to_path_buf()),
                Ok(_) => Err(format!(
                    "{} is a file. Give a folder to look in, or Read it.",
                    show(&named)
                )),
                Err(_) => Err(near::missing(&named, &fence, stop)),
            }
        })
        .await
    }

    async fn write(&self, ctx: &CallCtx, args: &Value) -> Result<Done, String> {
        let given = Args::new(args);
        let path = resolve(&given.need_text(FILE)?, &ctx.start_in)?;
        // A JSON file is sometimes sent as the object itself. Its order and
        // layout are lost by then, and both can matter.
        if let Some((name, Value::Object(_) | Value::Array(_))) = given.raw(CONTENT) {
            return Err(format!(
                "`{name}` must be the file's exact text as a string, not a JSON object or list. Nothing was written."
            ));
        }
        let content = given.need_text(CONTENT)?;
        self.change(ctx, path, Kind::Write, move |before| match before {
            None => Ok(content),
            // The file keeps the line ends it has.
            Some(before) if text::Lf::new(before).mostly_crlf() && !content.contains("\r\n") => {
                Ok(content.replace('\n', "\r\n"))
            }
            Some(_) => Ok(content),
        })
        .await
    }

    async fn edit(&self, ctx: &CallCtx, args: &Value) -> Result<Done, String> {
        let path = resolve(&Args::new(args).need_text(FILE)?, &ctx.start_in)?;
        let changes = edit::wanted(args)?;
        let creates = changes[0].old.is_empty();
        self.change(ctx, path, Kind::Edit { creates }, move |before| {
            edit::apply(before.unwrap_or_default(), &changes)
        })
        .await
    }

    /// Changes one file under its lock: checks that the agent knows what it
    /// replaces, makes the new text, and writes it.
    async fn change(
        &self,
        ctx: &CallCtx,
        path: PathBuf,
        kind: Kind,
        make: impl FnOnce(Option<&str>) -> Result<String, String> + Send + 'static,
    ) -> Result<Done, String> {
        let (fence, named) = (self.fence(), path.clone());
        let place = within(&path, move |_| fence.open(&named)).await?;
        let file = key(&place);
        let lock = tokio::time::timeout(TIME, self.inner.state.lock(&file))
            .await
            .map_err(|_| {
                format!(
                    "{} is still being changed by another call. Try again.",
                    show(&path)
                )
            })?;
        let (tools, agent, named) = (self.clone(), ctx.client_id.clone(), path.clone());
        let work = blocking(TIME, move |stop| {
            // Held until the bytes are down, even when the call is dropped.
            let _lock = lock;
            tools.change_now(&agent, &named, &place, kind, make, stop)
        });
        work.await?.unwrap_or_else(|| {
            Err(format!(
                "Writing {} is taking too long. Read it to see whether it changed.",
                show(&path)
            ))
        })
    }

    fn change_now(
        &self,
        agent: &str,
        path: &Path,
        place: &Path,
        kind: Kind,
        make: impl FnOnce(Option<&str>) -> Result<String, String>,
        stop: &Stop,
    ) -> Result<Done, String> {
        let state = &self.inner.state;
        let shown = show(path);
        let folder = place.parent().map(Path::to_path_buf);
        let before = match fs::metadata(place) {
            Ok(meta) if meta.is_dir() => {
                return Err(format!("{shown} is a folder. Give the path of a file."));
            }
            Ok(meta) if !meta.is_file() => {
                return Err(format!("{shown} is a device or pipe, not a file."));
            }
            Ok(meta) if meta.len() > read::MOST_WHOLE => {
                return Err(format!(
                    "{shown} is {}, too large to change with this tool.",
                    text::size(meta.len())
                ));
            }
            Ok(_) => Some(fs::read(place).map_err(|error| disk::explain(path, &error))?),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(disk::explain(path, &error)),
        };
        let Some(before) = before else {
            if matches!(kind, Kind::Edit { creates: false }) {
                return Err(near::missing(path, &self.fence(), stop));
            }
            let content = make(None)?;
            let after = content.clone().into_bytes();
            if stop.is_set() {
                return Err("The call was stopped before the file was written.".into());
            }
            disk::write(place, &after).map_err(|error| disk::explain(path, &error))?;
            state.saw(agent, &key(place), hash(&after));
            let added = text::lines(&content).len();
            let mut outcome = Outcome::text(format!("Created {shown} ({added} lines)."));
            outcome.change = Some(change_of(place, None, after, added, 0));
            return Ok(Done { outcome, folder });
        };

        let decoded = text::decode(&before);
        let seen = state.seen(agent, &key(place), &hash(&before));
        // An edit names the text it replaces, wherever the agent saw it. Only
        // replacing a whole file can lose what the agent never saw.
        if kind == Kind::Write {
            match seen {
                Seen::Current => {}
                Seen::Never if before.is_empty() => {}
                Seen::Never => {
                    return Err(format!(
                        "Read {shown} before replacing it, so nothing in it is lost by accident."
                    ));
                }
                Seen::Changed => {
                    return Err(format!(
                        "{shown} has changed since you last read it. Read it again, then make the change."
                    ));
                }
            }
        }
        let (old, encoding) = match (decoded, kind) {
            (Some(old), _) if old.exact => (old.text, old.encoding),
            (_, Kind::Write) => (String::new(), text::Encoding::Utf8 { bom: false }),
            _ => {
                return Err(format!(
                    "{shown} is not a text file this tool can change without damaging it."
                ));
            }
        };
        let new = make(Some(&old))?;
        let after = encoding.encode(&new)?;
        if after == before {
            return Ok(Done {
                outcome: Outcome::text(format!("{shown} already has exactly this content.")),
                folder,
            });
        }
        if stop.is_set() {
            return Err("The call was stopped before the file was written.".into());
        }
        disk::write(place, &after).map_err(|error| disk::explain(path, &error))?;
        // An edit shows only the lines around it, so a file the agent had not
        // seen whole still needs a Read before Write may replace it.
        if kind == Kind::Write || matches!(seen, Seen::Current) {
            state.saw(agent, &key(place), hash(&after));
        }
        let note = match seen {
            Seen::Changed => " Something else had changed this file since you last read it.",
            _ => "",
        };
        let changes = text::changes(&old, &new);
        let (added, removed) = (changes.added, changes.removed);
        let outcome = match kind {
            Kind::Write => Outcome::text(format!("Replaced {shown} (+{added} -{removed} lines).")),
            Kind::Edit { .. } => Outcome::text(format!(
                "Edited {shown} (+{added} -{removed} lines).{note} It now reads:\n{}",
                text::snippet(&new, &changes.places)
            )),
        };
        let change = change_of(place, Some(before), after, added, removed);
        Ok(Done {
            outcome: Outcome {
                change: Some(change),
                ..outcome
            },
            folder,
        })
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Write,
    /// `creates`: an empty `old_string` makes a new file.
    Edit {
        creates: bool,
    },
}

fn change_of(
    place: &Path,
    before: Option<Vec<u8>>,
    after: Vec<u8>,
    added: usize,
    removed: usize,
) -> FileChange {
    FileChange {
        path: PathBuf::from(show(place)),
        before,
        after,
        added,
        removed,
    }
}

const PROJECT: &[&str] = &["path", "project", "folder", "directory", "file_path", "cwd"];

fn listings(start: &str, access: Access) -> Vec<Value> {
    let tool = |name: &str,
                title: &str,
                about: String,
                properties: Value,
                required: &[&str],
                changes: bool| {
        json!({
            "name": name,
            "title": title,
            "description": about,
            "inputSchema": {
                "type": "object",
                "properties": properties,
                "required": required,
            },
            "annotations": {
                "title": title,
                "readOnlyHint": !changes,
                "destructiveHint": changes,
                // The same Edit twice does not find its text again.
                "idempotentHint": name != "Edit",
                "openWorldHint": false,
            },
        })
    };
    let text = |about: &str| json!({ "type": "string", "description": about });
    let count = |about: &str| json!({ "type": "integer", "minimum": 0, "description": about });
    let flag = |about: &str| json!({ "type": "boolean", "description": about });
    let path_note = format!("Absolute, or relative to {start}.");

    let mut tools = vec![
        tool(
            "OpenProject",
            "Open project",
            format!(
                "Start here when working on a project on the user's computer. Returns the project's instructions (AGENTS.md, CLAUDE.md), git state, how it is built, its skills and a short file tree. Relative paths begin at {start}."
            ),
            json!({ "path": text(&format!("The project's folder, or any file in it. {path_note}")) }),
            &["path"],
            false,
        ),
        tool(
            "Read",
            "Read file",
            format!(
                "Reads a file on the user's computer. Returns up to 2,000 lines, each with its line number and a tab before it; use offset and limit for other parts of a long file. Also shows pictures and notebooks, and lists a folder. Relative paths begin at {start}."
            ),
            json!({
                "file_path": text(&format!("The file. {path_note}")),
                "offset": count("Line to begin at, from 1."),
                "limit": count("How many lines to read."),
            }),
            &["file_path"],
            false,
        ),
        tool(
            "Glob",
            "Find files",
            format!(
                "Finds files on the user's computer by name pattern, such as **/*.ts or src/**/*.py, newest first, at most 100. Leaves out what .gitignore excludes. Searches {start} unless path is given."
            ),
            json!({
                "pattern": text("The pattern. Without a slash it fits names at any depth."),
                "path": text(&format!("Folder to look in. {path_note}")),
            }),
            &["pattern"],
            false,
        ),
        tool(
            "Grep",
            "Search in files",
            format!(
                "Searches file contents on the user's computer with a regular expression (ripgrep syntax; escape literal braces and brackets). Leaves out what .gitignore excludes, and binary files. Searches {start} unless path is given, so give the project's folder."
            ),
            json!({
                "pattern": text("The regular expression."),
                "path": text(&format!("File or folder to search. {path_note}")),
                "glob": text("Only files that fit, such as *.js or *.{ts,tsx}."),
                "type": text("Only this kind of file, such as js, py, rust or go."),
                "output_mode": {
                    "type": "string",
                    "enum": ["files_with_matches", "content", "count"],
                    "description": "files_with_matches (default) lists files, content shows the lines, count counts them per file.",
                },
                "-i": flag("Ignore case."),
                "-n": flag("Line numbers with content. On unless false."),
                "-A": count("Lines to show after each match, with content."),
                "-B": count("Lines to show before each match, with content."),
                "-C": count("Lines to show around each match, with content."),
                "multiline": flag("Let the pattern span lines, and . match line breaks."),
                "head_limit": count("At most this many lines or files. Default 250, 0 for no limit."),
            }),
            &["pattern"],
            false,
        ),
    ];
    if access >= Access::Edit {
        tools.push(tool(
            "Write",
            "Write file",
            format!("Creates a file on the user's computer, with any missing folders, or replaces a whole file. Read an existing file first. Use Edit for changes to part of a file. Relative paths begin at {start}."),
            json!({
                "file_path": text(&format!("The file. {path_note}")),
                "content": text("The whole new content."),
            }),
            &["file_path", "content"],
            true,
        ));
        tools.push(tool(
            "Edit",
            "Edit file",
            format!("Replaces exact text in a file on the user's computer. old_string must match the file exactly, indentation included and without line numbers, and be there only once unless replace_all is set. For several changes to one file give edits instead: they are made in order, all or none. Relative paths begin at {start}."),
            json!({
                "file_path": text(&format!("The file. {path_note}")),
                "old_string": text("The text to replace."),
                "new_string": text("The text to put there."),
                "replace_all": flag("Replace every occurrence."),
                "edits": {
                    "type": "array",
                    "description": "Several changes, instead of old_string and new_string.",
                    "items": {
                        "type": "object",
                        "properties": {
                            "old_string": { "type": "string" },
                            "new_string": { "type": "string" },
                            "replace_all": { "type": "boolean" },
                        },
                        "required": ["old_string", "new_string"],
                    },
                },
            }),
            &["file_path"],
            true,
        ));
    }
    tools
}

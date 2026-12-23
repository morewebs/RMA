//! What a project is: its root, its rules for agents, its git state, how it is
//! built, its skills, and a short tree.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::files::{Fence, Stop, Walk, hash, key, real};
use crate::paths::{home_dir, normalize, show};

const MOST_RULES: usize = 24_000;
const MOST_ENTRIES: usize = 120;
const GIT_TIME: Duration = Duration::from_secs(5);

/// Files that mark the top of a project when there is no repository.
const MARKS: &[&str] = &[
    "package.json",
    "Cargo.toml",
    "pyproject.toml",
    "go.mod",
    "Makefile",
    "composer.json",
    "Gemfile",
    "pom.xml",
    "build.gradle",
    "build.gradle.kts",
    "CMakeLists.txt",
    "deno.json",
];
const RULES: &[&str] = &[
    "AGENTS.md",
    "CLAUDE.md",
    ".claude/CLAUDE.md",
    "CLAUDE.local.md",
];

/// The project a real folder belongs to. The home folder, a drive and the
/// folders above home are never one: too much lives there.
pub(crate) fn root_of(folder: &Path) -> Option<PathBuf> {
    let home = home_dir().map(|home| key(&real(&home)));
    let inside: Vec<&Path> = folder
        .ancestors()
        .take_while(|dir| {
            let too_wide = home.as_ref().is_some_and(|home| home.starts_with(key(dir)));
            dir.parent().is_some() && !too_wide
        })
        .collect();
    let holds = |dir: &Path, names: &[&str]| names.iter().any(|name| dir.join(name).is_file());
    inside
        .iter()
        .find(|dir| dir.join(".git").exists())
        .or_else(|| inside.iter().rev().find(|dir| holds(dir, RULES)))
        .or_else(|| inside.iter().find(|dir| holds(dir, MARKS)))
        .map(|dir| dir.to_path_buf())
}

/// One file of project instructions.
pub(crate) struct Rule {
    path: PathBuf,
    text: String,
    from: Option<String>,
}

/// Stands for a rule's words, so a copy under another name is not shown again.
pub(crate) fn words_key(root: &Path, bytes: &[u8]) -> PathBuf {
    let hash = hash(bytes).map(|byte| format!("{byte:02x}")).concat();
    key(root).join(format!("words:{hash}"))
}

/// The rules for work in `folder`, from the project's root down. `wanted`
/// says whether to include a file, by its key and by its [`words_key`].
pub(crate) fn rules(
    root: &Path,
    folder: &Path,
    fence: &Fence,
    wanted: impl Fn(&Path) -> bool,
) -> Vec<Rule> {
    let mut dirs: Vec<&Path> = folder
        .ancestors()
        .take_while(|dir| dir.starts_with(root))
        .collect();
    dirs.reverse();
    let mut found = Vec::new();
    let mut keys = HashSet::new();
    let mut texts = HashSet::new();
    let mut add = |path: PathBuf, from: Option<String>, found: &mut Vec<Rule>| -> Option<String> {
        let place = real(&path);
        let key = key(&place);
        if fence.hides(&place) || !place.is_file() || !keys.insert(key.clone()) || !wanted(&key) {
            return None;
        }
        // Far longer files are not instructions.
        if fs::metadata(&place).ok()?.len() > 1_000_000 {
            return None;
        }
        let bytes = fs::read(&place).ok()?;
        let text = String::from_utf8_lossy(&bytes);
        let text = text.trim_start_matches('\u{feff}').trim().to_string();
        let fresh = wanted(&words_key(root, &bytes));
        if fresh && !text.is_empty() && texts.insert(text.clone()) {
            found.push(Rule {
                path,
                text: text.clone(),
                from,
            });
        }
        Some(text)
    };
    for dir in dirs {
        for name in RULES {
            let path = name
                .split('/')
                .fold(dir.to_path_buf(), |path, part| path.join(part));
            let holder = path.parent().unwrap_or(dir).to_path_buf();
            let Some(text) = add(path, None, &mut found) else {
                continue;
            };
            for import in imports(&text) {
                // Only the project's own files: a repository must not be able
                // to pull others into the conversation. The name is checked
                // before the disk is, because only looking at a network path
                // already signs in to its server.
                let path = normalize(&holder.join(&import));
                if !key_inside(&path, root) {
                    continue;
                }
                // And again for where links lead.
                let path = real(&path);
                if key_inside(&path, root) && is_text(&path) {
                    add(path, Some((*name).to_string()), &mut found);
                }
            }
        }
    }
    found
}

fn key_inside(path: &Path, root: &Path) -> bool {
    key(path).starts_with(key(root))
}

fn is_text(path: &Path) -> bool {
    path.is_file()
        && fs::metadata(path).is_ok_and(|meta| meta.len() <= 1_000_000)
        && fs::read(path)
            .is_ok_and(|bytes| std::str::from_utf8(&bytes).is_ok_and(|t| !t.contains('\0')))
}

/// Paths a rules file imports as `@path`, outside code.
fn imports(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut fenced = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") || line.trim_start().starts_with("~~~") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        // Every second piece between backticks is code.
        for plain in line.split('`').step_by(2) {
            for word in plain.split_whitespace() {
                let Some(path) = word.trim_start_matches(['(', '"', '\'']).strip_prefix('@') else {
                    continue;
                };
                let path = path.trim_end_matches(['.', ',', ';', ':', ')', '"', '\'', '!', '?']);
                if !path.is_empty() && !path.starts_with('~') {
                    found.push(path.to_string());
                }
            }
        }
    }
    found
}

/// The rules as text for an agent, or `None` when there are none.
pub(crate) fn render_rules(rules: &[Rule], folder: &Path) -> Option<String> {
    if rules.is_empty() {
        return None;
    }
    let mut out = format!(
        "<project-instructions>\nThe project's own instructions for work in {}. Follow them.\n",
        show(folder)
    );
    let mut left = MOST_RULES;
    for rule in rules {
        let from = rule
            .from
            .as_ref()
            .map(|from| format!(" (imported by {from})"))
            .unwrap_or_default();
        out.push_str(&format!("\n# {}{from}\n\n", show(&rule.path)));
        let all = rule.text.chars().count();
        if all <= left {
            left -= all;
            out.push_str(&rule.text);
            out.push('\n');
            continue;
        }
        out.extend(rule.text.chars().take(left));
        left = 0;
        out.push_str("\n[Cut here for length. Read the file for the rest.]\n");
    }
    out.push_str("</project-instructions>");
    Some(out)
}

/// Everything OpenProject says before the rules, for a real folder.
pub(crate) async fn overview(folder: &Path, fence: &Fence, stop: &Stop) -> String {
    let slow = {
        let (folder, fence, stop) = (folder.to_path_buf(), fence.clone(), stop.clone());
        tokio::task::spawn_blocking(move || {
            let root = root_of(&folder).unwrap_or_else(|| folder.clone());
            let mut out = String::new();
            let mut build = how_built(&folder);
            if build.is_empty() && root != folder {
                build = how_built(&root);
            }
            if !build.is_empty() {
                out.push_str(&format!("\nBuild and run:\n{}", build.join("\n")));
                out.push('\n');
            }
            let tree = tree(&folder, &fence, &stop);
            if !tree.is_empty() {
                out.push_str(&format!("\nFiles, two levels:\n{tree}"));
            }
            let skills = skills(&root, &folder, &fence);
            if !skills.is_empty() {
                out.push_str(
                    "\nSkills, instructions for particular tasks. Read the file to use one:\n",
                );
                out.push_str(&skills);
            }
            (root, out)
        })
    };
    let (slow, git) = tokio::join!(slow, git(folder, fence));
    let (root, rest) = slow.unwrap_or_else(|_| (folder.to_path_buf(), String::new()));
    let mut out = format!("Project: {}\n", show(folder));
    if root != folder {
        out.push_str(&format!("Part of: {}\n", show(&root)));
    }
    out.push_str(&git);
    out.push_str(&rest);
    out
}

// Git

/// Git, without waking anything up: on a Mac without developer tools,
/// `/usr/bin/git` opens an installer window.
fn git_program() -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        return [
            "/opt/homebrew/bin/git",
            "/usr/local/bin/git",
            "/Library/Developer/CommandLineTools/usr/bin/git",
            "/Applications/Xcode.app/Contents/Developer/usr/bin/git",
        ]
        .iter()
        .map(PathBuf::from)
        .find(|path| path.is_file());
    }
    let name = if cfg!(windows) { "git.exe" } else { "git" };
    let on_path = std::env::var_os("PATH").and_then(|path| {
        std::env::split_paths(&path)
            .filter(|dir| dir.is_absolute())
            .map(|dir| dir.join(name))
            .find(|path| path.is_file())
    });
    on_path.or_else(|| {
        let installed = [("ProgramFiles", "Git"), ("LOCALAPPDATA", "Programs\\Git")];
        installed.iter().find_map(|(variable, folder)| {
            let base = PathBuf::from(std::env::var_os(variable)?);
            Some(base.join(folder).join("cmd").join(name)).filter(|path| path.is_file())
        })
    })
}

async fn run_git(program: &Path, folder: &Path, args: &[&str]) -> Result<String, String> {
    let mut command = tokio::process::Command::new(program);
    command
        // Settings of the repository must not start programs here.
        .args(["-c", "core.fsmonitor=false", "-c", "core.quotepath=off"])
        .args(args)
        .current_dir(show(folder))
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_PAGER", "cat")
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    // CREATE_NO_WINDOW
    command.creation_flags(0x0800_0000);
    match tokio::time::timeout(GIT_TIME, command.output()).await {
        Err(_) => Err("git took too long".into()),
        Ok(Err(error)) => Err(error.to_string()),
        Ok(Ok(output)) if output.status.success() => {
            Ok(String::from_utf8_lossy(&output.stdout).into_owned())
        }
        Ok(Ok(output)) => {
            let error = String::from_utf8_lossy(&output.stderr);
            Err(error.lines().next().unwrap_or("git failed").to_string())
        }
    }
}

async fn git(folder: &Path, fence: &Fence) -> String {
    const MOST_DIRTY: usize = 20;
    let Some(top) = folder.ancestors().find(|dir| dir.join(".git").exists()) else {
        return "Git: not a repository\n".into();
    };
    let Some(program) = git_program() else {
        return format!("Git: {}(git itself was not found)\n", head_branch(top));
    };
    let (status, log) = tokio::join!(
        run_git(&program, folder, &["status", "--porcelain=v1", "--branch"]),
        run_git(&program, folder, &["log", "-5", "--format=%h %s (%cr)"])
    );
    let mut out = String::new();
    match status {
        Err(why) => out.push_str(&format!("Git: {}(no status: {why})\n", head_branch(top))),
        Ok(status) => {
            let mut lines = status.lines();
            let branch = lines.next().unwrap_or_default().trim_start_matches("## ");
            let dirty: Vec<&str> = lines
                .filter(|line| {
                    let path = line.get(3..).unwrap_or_default().trim_matches('"');
                    !fence.hides(&top.join(path))
                })
                .collect();
            out.push_str(&format!("Git: branch {}\n", branch.replace("...", " -> ")));
            // Git names files from the repository's root, wherever it runs.
            let from = if top == folder {
                ""
            } else {
                ", from the repository's root"
            };
            if dirty.is_empty() {
                out.push_str("No uncommitted changes.\n");
            } else {
                out.push_str(&format!("Uncommitted changes ({}){from}:\n", dirty.len()));
                for line in dirty.iter().take(MOST_DIRTY) {
                    out.push_str(&format!("{line}\n"));
                }
                if dirty.len() > MOST_DIRTY {
                    out.push_str(&format!("(and {} more)\n", dirty.len() - MOST_DIRTY));
                }
            }
        }
    }
    if let Ok(log) = log {
        if !log.trim().is_empty() {
            out.push_str(&format!("Last commits:\n{}\n", log.trim_end()));
        }
    }
    out
}

/// The branch as the repository's own files give it, for when git cannot say.
fn head_branch(top: &Path) -> String {
    let git = top.join(".git");
    let folder = match fs::read_to_string(&git) {
        // A worktree or submodule keeps a pointer here.
        Ok(pointer) => top.join(pointer.trim().trim_start_matches("gitdir:").trim()),
        Err(_) => git,
    };
    fs::read_to_string(folder.join("HEAD"))
        .ok()
        .and_then(|head| {
            Some(format!(
                "branch {} ",
                head.trim().strip_prefix("ref: refs/heads/")?
            ))
        })
        .unwrap_or_default()
}

// How it is built

fn how_built(folder: &Path) -> Vec<String> {
    let read = |name: &str| -> Option<String> {
        let path = folder.join(name);
        (fs::metadata(&path).ok()?.len() < 1_000_000).then(|| fs::read_to_string(&path).ok())?
    };
    let mut out = Vec::new();
    if let Some(package) =
        read("package.json").and_then(|text| serde_json::from_str::<Value>(&text).ok())
    {
        let manager = [
            ("pnpm-lock.yaml", "pnpm"),
            ("yarn.lock", "yarn"),
            ("bun.lock", "bun"),
            ("bun.lockb", "bun"),
        ]
        .iter()
        .find(|(lock, _)| folder.join(lock).is_file())
        .map_or("npm", |(_, name)| name);
        let scripts = package["scripts"]
            .as_object()
            .map(|scripts| scripts.keys().cloned().collect());
        out.push(format!(
            "package.json ({manager}): {}",
            listed(scripts.unwrap_or_default(), "no scripts")
        ));
    }
    if let Some(cargo) = read("Cargo.toml") {
        let name = toml_value(&cargo, "[package]", "name");
        let kind = if cargo.lines().any(|line| line.trim() == "[workspace]") {
            "workspace"
        } else {
            "package"
        };
        out.push(format!(
            "Cargo.toml: {kind}{}",
            name.map(|name| format!(" {name}")).unwrap_or_default()
        ));
    }
    if let Some(python) = read("pyproject.toml") {
        let name = toml_value(&python, "[project]", "name")
            .or_else(|| toml_value(&python, "[tool.poetry]", "name"));
        let mut scripts = toml_keys(&python, "[project.scripts]");
        scripts.extend(toml_keys(&python, "[tool.poetry.scripts]"));
        out.push(format!(
            "pyproject.toml: {}, {}",
            name.unwrap_or_else(|| "no name".into()),
            listed(scripts, "no scripts")
        ));
    }
    if let Some(make) = read("Makefile").or_else(|| read("makefile")) {
        let mut targets: Vec<String> = Vec::new();
        for line in make.lines() {
            let Some((name, rest)) = line.split_once(':') else {
                continue;
            };
            let plain = !name.is_empty()
                && name
                    .chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '/'));
            if plain && !rest.starts_with('=') && !targets.iter().any(|known| known == name) {
                targets.push(name.to_string());
            }
        }
        out.push(format!("Makefile: {}", listed(targets, "no targets")));
    }
    if let Some(go) = read("go.mod") {
        let module = go
            .lines()
            .find_map(|line| line.trim().strip_prefix("module "));
        out.push(format!(
            "go.mod: module {}",
            module.unwrap_or("without a name").trim()
        ));
    }
    out
}

fn listed(mut names: Vec<String>, none: &str) -> String {
    const MOST: usize = 30;
    let all = names.len();
    if all == 0 {
        return none.into();
    }
    names.truncate(MOST);
    let more = if all > MOST {
        format!(" and {} more", all - MOST)
    } else {
        String::new()
    };
    format!("{}{more}", names.join(", "))
}

fn toml_section<'a>(text: &'a str, header: &'a str) -> impl Iterator<Item = (&'a str, &'a str)> {
    text.lines()
        .map(str::trim)
        .skip_while(move |line| *line != header)
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_once('='))
        .map(|(name, value)| (name.trim(), value.trim()))
}

fn toml_value(text: &str, header: &str, name: &str) -> Option<String> {
    let (_, value) = toml_section(text, header).find(|(key, _)| *key == name)?;
    let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;
    Some(value[1..].split(quote).next()?.to_string())
}

fn toml_keys(text: &str, header: &str) -> Vec<String> {
    toml_section(text, header)
        .map(|(name, _)| name.trim_matches('"').to_string())
        .collect()
}

// Tree

fn tree(folder: &Path, fence: &Fence, stop: &Stop) -> String {
    let walk = Walk::new(folder, fence, stop, Instant::now() + Duration::from_secs(3));
    let mut top: Vec<(bool, String)> = Vec::new();
    let mut below: Vec<(String, String)> = Vec::new();
    let mut cut = false;
    for entry in walk.builder(false).max_depth(Some(2)).build().flatten() {
        if walk.over() || below.len() > 20_000 {
            cut = true;
            break;
        }
        let is_dir = entry.file_type().is_some_and(|kind| kind.is_dir());
        let name = entry.file_name().to_string_lossy().into_owned();
        match entry.depth() {
            1 => top.push((!is_dir, name)),
            2 => {
                let parent = entry.path().parent().and_then(Path::file_name);
                let parent = parent
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_default();
                below.push((parent, if is_dir { format!("{name}/") } else { name }));
            }
            _ => {}
        }
    }
    top.sort();
    below.sort();
    let dirs = top
        .iter()
        .take(MOST_ENTRIES)
        .filter(|(file, _)| !file)
        .count();
    let mut left = MOST_ENTRIES.saturating_sub(top.len());
    let mut out = String::new();
    let mut files = Vec::new();
    for (index, (is_file, name)) in top.iter().take(MOST_ENTRIES).enumerate() {
        if *is_file {
            files.push(name.as_str());
            continue;
        }
        let inside: Vec<&str> = below
            .iter()
            .filter(|(parent, _)| parent == name)
            .map(|(_, name)| name.as_str())
            .collect();
        // What small folders leave over goes to the ones after them.
        let share = left
            .div_ceil(dirs.saturating_sub(index).max(1))
            .min(inside.len());
        left -= share;
        let more = match inside.len() - share {
            0 => String::new(),
            1 if share == 0 => "(1 entry)".into(),
            n if share == 0 => format!("({n} entries)"),
            n => format!(", and {n} more"),
        };
        out.push_str(
            format!("{name}/: {}{more}", inside[..share].join(", ")).trim_end_matches([' ', ':']),
        );
        out.push('\n');
    }
    if !files.is_empty() {
        out.push_str(&files.join(", "));
        out.push('\n');
    }
    if top.len() > MOST_ENTRIES {
        out.push_str(&format!("(and {} more here)\n", top.len() - MOST_ENTRIES));
    }
    if cut {
        out.push_str("(This folder is large, so the list was stopped early.)\n");
    }
    out
}

// Skills

fn skills(root: &Path, folder: &Path, fence: &Fence) -> String {
    const MOST: usize = 60;
    let mut names = HashSet::new();
    let mut rows = Vec::new();
    let bases = if root == folder {
        vec![folder]
    } else {
        vec![folder, root]
    };
    for base in bases {
        for home in [".claude", ".agents"] {
            let Ok(entries) = fs::read_dir(base.join(home).join("skills")) else {
                continue;
            };
            let mut files: Vec<PathBuf> = entries
                .flatten()
                .map(|entry| entry.path().join("SKILL.md"))
                .collect();
            files.sort();
            for file in files {
                if fence.hides(&real(&file)) {
                    continue;
                }
                let Ok(text) = fs::read_to_string(&file) else {
                    continue;
                };
                let folder_name = file
                    .parent()
                    .and_then(Path::file_name)
                    .map(|n| n.to_string_lossy().into_owned());
                let name = front_matter(&text, "name")
                    .or(folder_name)
                    .unwrap_or_default();
                if !names.insert(name.clone()) {
                    continue;
                }
                let about = front_matter(&text, "description").unwrap_or_default();
                let short: String = about.chars().take(300).collect();
                let dots = if short.len() < about.len() { "..." } else { "" };
                rows.push(format!("- {name}: {short}{dots} ({})\n", show(&file)));
            }
        }
    }
    let more = rows.len().saturating_sub(MOST);
    rows.truncate(MOST);
    let mut out: String = rows.concat();
    if more > 0 {
        out.push_str(&format!("(and {more} more)\n"));
    }
    out
}

/// One text value of a skill's YAML header, folded to a single line.
fn front_matter(text: &str, name: &str) -> Option<String> {
    let text = text.trim_start_matches('\u{feff}');
    let mut lines = text.lines();
    if lines.next()?.trim_end() != "---" {
        return None;
    }
    let mut lines = lines.take_while(|line| line.trim_end() != "---").peekable();
    while let Some(line) = lines.next() {
        let Some(value) = line
            .strip_prefix(name)
            .and_then(|rest| rest.strip_prefix(':'))
        else {
            continue;
        };
        let value = value.trim();
        let mut parts = Vec::new();
        if !matches!(value, "|" | ">" | "|-" | ">-" | "|+" | ">+") {
            parts.push(value);
        }
        while let Some(more) =
            lines.next_if(|line| line.starts_with([' ', '\t']) || line.is_empty())
        {
            parts.push(more.trim());
        }
        let value = parts.join(" ");
        let value = value.trim();
        let bare = ['"', '\'']
            .iter()
            .find_map(|quote| value.strip_prefix(*quote)?.strip_suffix(*quote));
        return Some(bare.unwrap_or(value).to_string()).filter(|value| !value.is_empty());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_are_words_outside_code() {
        let text = "See @docs/a.md, and (@b.md).\nmail me@x.org `@code.md`\n```\n@fenced.md\n```\n@~/secret\n@last.md";
        assert_eq!(imports(text), ["docs/a.md", "b.md", "last.md"]);
    }

    #[test]
    fn skill_headers_in_every_shape() {
        let read = |text: &str| front_matter(text, "description");
        assert_eq!(
            read("---\nname: a\ndescription: \"One: two\"\n---\n").unwrap(),
            "One: two"
        );
        assert_eq!(
            read("---\ndescription: >-\n  One\n  two\nname: a\n---\n").unwrap(),
            "One two"
        );
        assert_eq!(read("no header\ndescription: x"), None);
    }

    #[test]
    fn the_home_folder_is_not_a_project() {
        let home = real(&home_dir().unwrap());
        assert_eq!(root_of(&home), None);
        assert_eq!(root_of(home.parent().unwrap()), None);
    }
}

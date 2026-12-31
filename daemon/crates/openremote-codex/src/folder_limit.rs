//! A chat whose commands and file edits can change files only in its folder.
//!
//! Codex's plain `workspace-write` sandbox is not enough: a command the
//! user's own rules allow runs outside it, and so does anything a person
//! approves. A permission profile that denies a read keeps allowed commands
//! inside, and an approval policy that never offers to leave the sandbox does
//! the rest. Whatever Codex runs outside its sandbox is turned off. Checked
//! against codex 0.179.0.

use std::path::{Path, PathBuf};

use openremote_harness::{DriverError, FolderLimit, SpawnOptions};
use serde_json::{Value, json};

pub(crate) const PROFILE: &str = "rma-folder";

/// What Codex would run outside its sandbox, or let change the rules.
const OFF: &[&str] = &[
    "apps",
    "browser_use",
    "browser_use_external",
    "computer_use",
    "hooks",
    "image_generation",
    "in_app_browser",
    "memories",
    "multi_agent",
    "multi_agent_v2",
    "plugins",
    "remote_plugin",
    "skill_mcp_dependency_install",
];

/// What other programs, and RMA, run or obey when they open the folder. A
/// command can't change these or make them, whether they are there or not.
const RUN_LATER: &[&str] = &[
    ".git",
    ".codex",
    ".agents",
    ".claude",
    ".mcp.json",
    ".vscode",
    ".cursor",
    ".idea",
    ".zed",
    ".devcontainer",
    ".husky",
    ".githooks",
    ".envrc",
    ".gemini",
    ".grok",
    ".opencode",
    "opencode.json",
    "opencode.jsonc",
    ".pi",
];

/// How much of a folder is looked through for other repositories.
const MOST_FOLDERS: usize = 50_000;
const MOST_FOUND: usize = 64;

/// The limit this chat runs under. A ChatGPT plan chat needs none of it: it
/// is read-only and has no tools.
pub(crate) fn of(opts: &SpawnOptions) -> Option<&FolderLimit> {
    opts.folder_limit
        .as_ref()
        .filter(|_| opts.codex_plan_token.is_none())
}

/// A JSON string is a TOML string too.
fn quoted(path: &Path) -> String {
    json!(path.to_string_lossy()).to_string()
}

/// The git data of the repositories inside `folder`, as paths from it: a
/// repository's settings and hooks name programs. Only near the top, so that a
/// large folder does not hold up the start. One it can't look through that far
/// is refused: a repository left out would be open to the bot. A folder that
/// can't be opened is named itself, so that a command can't open it either.
fn nested_git(
    folder: &Path,
    most_folders: usize,
    most_found: usize,
) -> Result<Vec<String>, DriverError> {
    const DEEPEST: usize = 4;
    let mut found = Vec::new();
    let mut ahead = std::collections::VecDeque::from([(folder.to_path_buf(), String::new(), 0)]);
    let mut seen = 0;
    while let Some((dir, from, depth)) = ahead.pop_front() {
        seen += 1;
        if seen > most_folders {
            return Err(unfit(
                "it is too large to look through for other Git repositories",
            ));
        }
        // Some folders give their names, but nothing behind them.
        let entries = std::fs::metadata(dir.join("."))
            .and_then(|_| std::fs::read_dir(&dir))
            .and_then(|entries| entries.collect::<Result<Vec<_>, _>>());
        let entries = match entries {
            Ok(entries) => entries,
            // The chat's folder is gone: Codex says so when it starts there.
            Err(err) if depth == 0 && err.kind() == std::io::ErrorKind::NotFound => break,
            Err(_) if depth == 0 => return Err(unfit("RMA can't open it")),
            Err(_) => {
                found.push(from.trim_end_matches('/').to_string());
                continue;
            }
        };
        for entry in entries {
            // Not knowing what it is counts as a folder.
            let folder = entry.file_type().map_or(true, |kind| kind.is_dir());
            let name = match entry.file_name().into_string() {
                Ok(name) => name,
                // Codex could not be told its name.
                Err(name) if folder && depth < DEEPEST => {
                    return Err(unfit(&format!(
                        "the name of its folder {from}{} is not valid text",
                        name.to_string_lossy()
                    )));
                }
                Err(_) => continue,
            };
            let path = format!("{from}{name}");
            if name == ".git" {
                if depth > 0 {
                    found.push(path);
                }
            } else if depth < DEEPEST && folder {
                ahead.push_back((entry.path(), format!("{path}/"), depth + 1));
            }
        }
    }
    if found.len() > most_found {
        return Err(unfit(&format!(
            "it holds more than {most_found} other Git repositories, or folders RMA can't open"
        )));
    }
    found.sort();
    Ok(found)
}

/// The start ends here over the folder, not over Codex.
fn unfit(why: &str) -> DriverError {
    DriverError::Limited(format!(
        "This bot can't be kept to its folder: {why}. Choose another folder, or turn its limit off."
    ))
}

/// The `-c` words that define the profile and turn the rest off.
pub(crate) fn overrides(
    limit: &FolderLimit,
    opts: &SpawnOptions,
) -> Result<Vec<String>, DriverError> {
    // Plan reads and changes nothing.
    let folder = if opts
        .permission_mode
        .as_deref()
        .is_some_and(|word| word == "plan" || openremote_core::model::plan_base(word).is_some())
    {
        "read"
    } else {
        "write"
    };
    let tmp = quoted(&limit.tmp);
    let denied: String = limit
        .unreadable
        .iter()
        .map(|path| format!("{}=\"deny\",", quoted(path)))
        .collect();
    let kept: String = RUN_LATER
        .iter()
        .map(ToString::to_string)
        .chain(nested_git(&opts.cwd, MOST_FOLDERS, MOST_FOUND)?)
        .map(|path| format!(",{}=\"read\"", json!(path)))
        .collect();
    let mut words = vec![
        format!("default_permissions=\"{PROFILE}\""),
        format!(
            "permissions.{PROFILE}={{filesystem={{\":root\"=\"read\",\":workspace_roots\"={{\".\"=\"{folder}\"{kept}}},{denied}{tmp}=\"write\"}},network={{enabled=false}}}}"
        ),
        format!("shell_environment_policy.set={{TMPDIR={tmp},TEMP={tmp},TMP={tmp}}}"),
        "notify=[]".to_string(),
        // Codex searches outside its sandbox: a question can carry a file out.
        "web_search=\"disabled\"".to_string(),
    ];
    if cfg!(windows) {
        // Named outright: Codex then fails where it can't, and never falls
        // back to a weaker sandbox.
        words.push("windows.sandbox=\"mxc\"".to_string());
    }
    words.extend(
        OFF.iter()
            .map(|feature| format!("features.{feature}=false")),
    );
    Ok(words
        .into_iter()
        .flat_map(|word| ["-c".to_string(), word])
        .collect())
}

/// Puts the limit on a thread call, whatever the chat's permission is.
pub(crate) fn limit_thread(params: &mut Value, opts: &SpawnOptions) {
    if let Some(params) = params.as_object_mut() {
        params.remove("sandbox");
    }
    params["permissions"] = json!(PROFILE);
    // A command or an edit is never offered a way out, since a yes would run
    // it outside. An MCP tool still asks: that leaves nothing.
    if opts.permission_mode.as_deref() != Some("never") {
        params["approvalPolicy"] = json!({"granular": {
            "sandbox_approval": false,
            "rules": false,
            "skill_approval": false,
            "request_permissions": false,
            "mcp_elicitations": true,
        }});
    }
    if opts.permission_mode.as_deref() == Some("bypass_permissions") {
        for server in &opts.mcp_servers {
            params["config"][format!("mcp_servers.{}.default_tools_approval_mode", server.id)] =
                json!("approve");
        }
    }
}

/// Turns off every MCP server of the user's and the folder's Codex config:
/// their programs run outside the sandbox. Refuses a Codex that would still
/// search the web.
pub(crate) fn turn_off_the_rest(
    params: &mut Value,
    config_read: &Value,
    opts: &SpawnOptions,
) -> Result<(), DriverError> {
    let config = config_read
        .get("config")
        .and_then(Value::as_object)
        .ok_or_else(|| cannot("it did not say which MCP servers it would start"))?;
    if config.get("web_search") != Some(&json!("disabled")) {
        return Err(cannot("its web search can't be turned off"));
    }
    let servers = config.get("mcp_servers").and_then(Value::as_object);
    for id in servers.into_iter().flat_map(|servers| servers.keys()) {
        if opts.mcp_servers.iter().any(|own| &own.id == id) {
            continue;
        }
        // The id becomes one segment of a dotted keyPath.
        let plain = !id.is_empty()
            && id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
        if !plain {
            return Err(cannot(&format!(
                "its MCP server '{id}' can't be turned off for this chat"
            )));
        }
        params["config"][format!("mcp_servers.{id}.enabled")] = json!(false);
    }
    Ok(())
}

/// Whether the thread runs as asked. An older Codex drops words it does not
/// know, and an administrator's settings can win over ours.
pub(crate) fn verify(
    result: &Value,
    asked: &Value,
    limit: &FolderLimit,
    cwd: &Path,
) -> Result<(), DriverError> {
    let same = |said: &str, path: &Path| {
        let whole = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        whole(Path::new(said)) == whole(path)
    };
    let only = |list: Option<&Value>, path: &Path| {
        list.and_then(Value::as_array).is_some_and(|roots| {
            roots
                .iter()
                .all(|root| root.as_str().is_some_and(|root| same(root, path)))
        })
    };
    let sandbox = &result["sandbox"];
    let applied = result.pointer("/activePermissionProfile/id") == Some(&json!(PROFILE))
        && result["approvalPolicy"] == asked["approvalPolicy"]
        && matches!(
            sandbox["type"].as_str(),
            Some("workspaceWrite" | "readOnly")
        )
        && sandbox["networkAccess"] == json!(false)
        && only(result.get("runtimeWorkspaceRoots"), cwd)
        && sandbox
            .get("writableRoots")
            .is_none_or(|roots| only(Some(roots), &limit.tmp));
    if applied {
        Ok(())
    } else {
        Err(cannot("it did not take the limit"))
    }
}

/// The two folders made to see that the limit holds: one it must refuse, and
/// one it must allow, or a sandbox that runs nothing would pass.
pub(crate) struct Probe {
    pub outside: PathBuf,
    pub inside: PathBuf,
}

impl Probe {
    pub(crate) fn new(limit: &FolderLimit, cwd: &Path) -> Result<Self, DriverError> {
        let name = format!("probe-{}", uuid::Uuid::new_v4().simple());
        let around = limit
            .tmp
            .parent()
            .filter(|around| !around.starts_with(cwd))
            .ok_or_else(|| cannot("its folder holds RMA's own files"))?;
        Ok(Self {
            outside: around.join(&name),
            inside: limit.tmp.join(&name),
        })
    }

    /// The `command/exec` call that makes `folder` under the limit.
    pub(crate) fn call(folder: &Path, cwd: &Path) -> Value {
        let folder = folder.to_string_lossy();
        let mut command = if cfg!(windows) {
            vec!["cmd.exe", "/d", "/c", "mkdir"]
        } else {
            vec!["mkdir"]
        };
        command.push(&folder);
        json!({
            "command": command,
            "cwd": cwd,
            "permissionProfile": PROFILE,
            "timeoutMs": 20_000,
        })
    }

    /// What the two calls came to, going by the disk. Leaves nothing behind.
    pub(crate) fn verdict(&self, outside: &Value, inside: &Value) -> Result<(), DriverError> {
        let made = |folder: &Path| std::fs::remove_dir(folder).is_ok() || folder.exists();
        let (escaped, allowed) = (made(&self.outside), made(&self.inside));
        if escaped || outside["exitCode"] == json!(0) {
            return Err(cannot("a test command got out of the folder"));
        }
        if !allowed || inside["exitCode"] != json!(0) {
            return Err(cannot("a test command did not run"));
        }
        Ok(())
    }
}

/// The start ends here, with the reason the chat shows.
pub(crate) fn cannot(why: &str) -> DriverError {
    DriverError::Limited(format!(
        "Codex can't keep this bot to its folder on this computer: {why}. Update Codex, or turn the limit off."
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(mode: Option<&str>) -> SpawnOptions {
        SpawnOptions {
            cwd: PathBuf::from("/work/bot"),
            permission_mode: mode.map(String::from),
            mcp_servers: vec![openremote_harness::McpServer {
                id: "openremote".into(),
                command: "rma".into(),
                args: vec![],
            }],
            folder_limit: Some(FolderLimit {
                tmp: PathBuf::from("/data/limit/c1/tmp"),
                unreadable: vec![PathBuf::from("/data/a \"b\"/token")],
            }),
            ..Default::default()
        }
    }

    fn words(opts: &SpawnOptions) -> Vec<String> {
        let words = overrides(of(opts).expect("limited"), opts).unwrap();
        assert!(words.chunks(2).all(|pair| pair[0] == "-c"));
        words.into_iter().skip(1).step_by(2).collect()
    }

    #[test]
    fn the_profile_writes_the_folder_and_its_own_tmp_only() {
        let words = words(&opts(Some("bypass_permissions")));
        assert_eq!(words[0], "default_permissions=\"rma-folder\"");
        assert_eq!(
            words[1],
            r#"permissions.rma-folder={filesystem={":root"="read",":workspace_roots"={"."="write",".git"="read",".codex"="read",".agents"="read",".claude"="read",".mcp.json"="read",".vscode"="read",".cursor"="read",".idea"="read",".zed"="read",".devcontainer"="read",".husky"="read",".githooks"="read",".envrc"="read",".gemini"="read",".grok"="read",".opencode"="read","opencode.json"="read","opencode.jsonc"="read",".pi"="read"},"/data/a \"b\"/token"="deny","/data/limit/c1/tmp"="write"},network={enabled=false}}"#
        );
        assert!(words.contains(&"web_search=\"disabled\"".to_string()));
        for off in [
            "hooks",
            "plugins",
            "apps",
            "multi_agent",
            "browser_use",
            "computer_use",
        ] {
            assert!(words.contains(&format!("features.{off}=false")), "{off}");
        }
        assert_eq!(
            words.iter().any(|word| word == "windows.sandbox=\"mxc\""),
            cfg!(windows)
        );
    }

    #[test]
    fn the_git_data_of_repositories_inside_is_only_read() {
        let dir = std::env::temp_dir().join(format!("rma-nested-{}", uuid::Uuid::new_v4()));
        for made in [
            "one/.git",
            "a/b \"c\"/.git",
            ".git",
            "a/plain",
            "1/2/3/4/5/.git",
        ] {
            // Windows has no such name.
            let made = made.replace('"', if cfg!(windows) { "'" } else { "\"" });
            std::fs::create_dir_all(dir.join(made)).unwrap();
        }
        // A worktree and a submodule have a file there.
        std::fs::create_dir(dir.join("two")).unwrap();
        std::fs::write(dir.join("two/.git"), "gitdir: x").unwrap();
        let mut opts = opts(None);
        opts.cwd = dir.clone();
        let profile = &words(&opts)[1];
        for kept in ["one/.git", "two/.git"] {
            assert!(
                profile.contains(&format!(",\"{kept}\"=\"read\"")),
                "{profile}"
            );
        }
        let odd = if cfg!(windows) {
            "a/b 'c'/.git"
        } else {
            "a/b \\\"c\\\"/.git"
        };
        assert!(
            profile.contains(&format!(",\"{odd}\"=\"read\"")),
            "{profile}"
        );
        // Named twice, Codex would not start.
        assert_eq!(profile.matches("\".git\"=").count(), 1, "{profile}");
        assert!(!profile.contains("1/2"), "{profile}");
        // One left out would be open to the bot, so the start ends instead.
        assert_eq!(nested_git(&dir, 100, 3).unwrap().len(), 3);
        for (most_folders, most_found, why) in [(3, 3, "too large"), (100, 2, "more than 2")] {
            let refused = nested_git(&dir, most_folders, most_found).unwrap_err();
            let refused = refused.to_string();
            assert!(refused.contains(why), "{refused}");
            assert!(refused.contains("Choose another folder"), "{refused}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Otherwise a command could open one and change a repository in it.
    #[cfg(unix)]
    #[test]
    fn a_folder_that_cannot_be_opened_is_only_read() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("rma-closed-{}", uuid::Uuid::new_v4()));
        let set = |name: &str, mode: u32| {
            let mode = std::fs::Permissions::from_mode(mode);
            std::fs::set_permissions(dir.join(name), mode).unwrap();
        };
        let closed = [("vendor", 0o000), ("a/names only", 0o444)];
        for (name, mode) in closed {
            std::fs::create_dir_all(dir.join(name).join(".git")).unwrap();
            set(name, mode);
        }
        let found = nested_git(&dir, 100, 2);
        let over = nested_git(&dir, 100, 1);
        // An administrator opens every folder, and sees the repository.
        let all = std::fs::read_dir(dir.join("vendor")).is_ok();
        let itself = nested_git(&dir.join("vendor"), 100, 2);
        assert_eq!(itself.is_err(), !all);
        for (name, _) in closed {
            set(name, 0o755);
        }
        let expected = if all {
            ["a/names only/.git", "vendor/.git"]
        } else {
            ["a/names only", "vendor"]
        };
        assert_eq!(found.unwrap(), expected);
        assert!(over.unwrap_err().to_string().contains("can't open"));
        assert!(nested_git(&dir.join("gone"), 100, 2).unwrap().is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Only Linux has such names.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_folder_whose_name_is_not_text_ends_the_start() {
        use std::os::unix::ffi::OsStrExt;
        let dir = std::env::temp_dir().join(format!("rma-named-{}", uuid::Uuid::new_v4()));
        let odd = |name: &[u8]| dir.join("a").join(std::ffi::OsStr::from_bytes(name));
        std::fs::create_dir_all(dir.join("a")).unwrap();
        std::fs::write(odd(b"file\xff"), "x").unwrap();
        assert!(nested_git(&dir, 100, 1).unwrap().is_empty());
        std::fs::create_dir(odd(b"folder\xff")).unwrap();
        let refused = nested_git(&dir, 100, 1).unwrap_err().to_string();
        assert!(refused.contains("a/folder"), "{refused}");
        assert!(refused.contains("Choose another folder"), "{refused}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn plan_writes_nothing_in_the_folder() {
        assert!(
            words(&opts(Some("plan+bypass_permissions")))[1]
                .contains(r#"":workspace_roots"={"."="read""#)
        );
        assert!(words(&opts(Some("plan")))[1].contains(r#"":workspace_roots"={"."="read""#));
        assert!(words(&opts(None))[1].contains(r#"":workspace_roots"={"."="write""#));
    }

    #[test]
    fn a_chatgpt_plan_chat_has_no_tools_to_limit() {
        let mut plan = opts(None);
        plan.codex_plan_token = Some(openremote_core::EndpointSecret::new("fake".into()));
        assert!(of(&plan).is_none());
    }

    #[test]
    fn the_users_servers_and_the_web_are_off_and_ours_stays() {
        let opts = opts(None);
        let mut params = json!({});
        let read = json!({"config": {"web_search": "disabled", "mcp_servers": {
            "openremote": {}, "github": {}, "my-db_2": {"command": "x"},
        }}});
        turn_off_the_rest(&mut params, &read, &opts).unwrap();
        assert_eq!(
            params["config"],
            json!({"mcp_servers.github.enabled": false, "mcp_servers.my-db_2.enabled": false})
        );
        let none = json!({"config": {"web_search": "disabled"}});
        turn_off_the_rest(&mut params, &none, &opts).unwrap();
        // An administrator's setting won, or an older Codex does not say.
        for web in [json!("live"), json!("cached"), Value::Null] {
            let read = json!({"config": {"web_search": web}});
            let refused = turn_off_the_rest(&mut params, &read, &opts).unwrap_err();
            assert!(refused.to_string().contains("web search"), "{refused}");
        }
        // One that can't be named, and a Codex that says nothing, end the start.
        let odd = json!({"config": {"web_search": "disabled", "mcp_servers": {"a.b": {}}}});
        assert!(turn_off_the_rest(&mut params, &odd, &opts).is_err());
        assert!(turn_off_the_rest(&mut params, &json!({}), &opts).is_err());
    }

    #[test]
    fn a_thread_that_did_not_take_the_limit_is_refused() {
        let opts = opts(None);
        let limit = of(&opts).unwrap();
        let mut asked = json!({"sandbox": "danger-full-access"});
        limit_thread(&mut asked, &opts);
        let good = json!({
            "activePermissionProfile": {"id": "rma-folder", "extends": null},
            "approvalPolicy": asked["approvalPolicy"],
            "sandbox": {
                "type": "workspaceWrite",
                "networkAccess": false,
                "writableRoots": ["/data/limit/c1/tmp"],
            },
            "runtimeWorkspaceRoots": ["/work/bot"],
        });
        let check = |result: &Value| verify(result, &asked, limit, &opts.cwd);
        assert!(check(&good).is_ok());
        for (at, value) in [
            ("/activePermissionProfile", Value::Null),
            ("/activePermissionProfile/id", json!(":workspace")),
            ("/approvalPolicy", json!("on-request")),
            ("/sandbox/type", json!("dangerFullAccess")),
            ("/sandbox/networkAccess", json!(true)),
            ("/sandbox/writableRoots", json!(["/data/limit/c1/tmp", "/"])),
            ("/runtimeWorkspaceRoots", json!(["/work/bot", "/work"])),
            ("/runtimeWorkspaceRoots", Value::Null),
        ] {
            let mut bad = good.clone();
            *bad.pointer_mut(at).unwrap() = value;
            assert!(check(&bad).is_err(), "{at}");
        }
        // An older Codex answers without these fields.
        assert!(check(&json!({"sandbox": {"type": "workspaceWrite"}})).is_err());
    }

    #[test]
    fn the_probe_goes_by_what_is_on_disk() {
        let dir = std::env::temp_dir().join(format!("rma-limit-{}", uuid::Uuid::new_v4()));
        let limit = FolderLimit {
            tmp: dir.join("tmp"),
            unreadable: vec![],
        };
        std::fs::create_dir_all(&limit.tmp).unwrap();
        let (ran, failed) = (json!({"exitCode": 0}), json!({"exitCode": 1}));
        let probe = Probe::new(&limit, Path::new("/work/bot")).unwrap();
        // Nothing ran at all.
        assert!(probe.verdict(&failed, &failed).is_err());
        assert!(probe.verdict(&failed, &ran).is_err());
        // It holds.
        std::fs::create_dir(&probe.inside).unwrap();
        assert!(probe.verdict(&failed, &ran).is_ok());
        assert!(!probe.inside.exists());
        // It got out, whatever the command said.
        std::fs::create_dir(&probe.inside).unwrap();
        std::fs::create_dir(&probe.outside).unwrap();
        assert!(probe.verdict(&failed, &ran).is_err());
        assert!(!probe.outside.exists());
        // A folder around RMA's own files has no outside to test.
        assert!(Probe::new(&limit, &dir).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

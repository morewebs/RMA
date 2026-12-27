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

/// The `-c` words that define the profile and turn the rest off.
pub(crate) fn overrides(limit: &FolderLimit, opts: &SpawnOptions) -> Vec<String> {
    // Plan reads and changes nothing.
    let folder = if opts.permission_mode.as_deref() == Some("plan") {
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
    let mut words = vec![
        format!("default_permissions=\"{PROFILE}\""),
        format!(
            "permissions.{PROFILE}={{filesystem={{\":root\"=\"read\",\":workspace_roots\"={{\".\"=\"{folder}\",\".git\"=\"read\",\".codex\"=\"read\",\".agents\"=\"read\"}},{denied}{tmp}=\"write\"}},network={{enabled=false}}}}"
        ),
        format!("shell_environment_policy.set={{TMPDIR={tmp},TEMP={tmp},TMP={tmp}}}"),
        "notify=[]".to_string(),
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
    words
        .into_iter()
        .flat_map(|word| ["-c".to_string(), word])
        .collect()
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
/// their programs run outside the sandbox.
pub(crate) fn turn_off_servers(
    params: &mut Value,
    config_read: &Value,
    opts: &SpawnOptions,
) -> Result<(), DriverError> {
    let config = config_read
        .get("config")
        .and_then(Value::as_object)
        .ok_or_else(|| cannot("it did not say which MCP servers it would start"))?;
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
        let words = overrides(of(opts).expect("limited"), opts);
        assert!(words.chunks(2).all(|pair| pair[0] == "-c"));
        words.into_iter().skip(1).step_by(2).collect()
    }

    #[test]
    fn the_profile_writes_the_folder_and_its_own_tmp_only() {
        let words = words(&opts(Some("bypass_permissions")));
        assert_eq!(words[0], "default_permissions=\"rma-folder\"");
        assert_eq!(
            words[1],
            r#"permissions.rma-folder={filesystem={":root"="read",":workspace_roots"={"."="write",".git"="read",".codex"="read",".agents"="read"},"/data/a \"b\"/token"="deny","/data/limit/c1/tmp"="write"},network={enabled=false}}"#
        );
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
    fn plan_writes_nothing_in_the_folder() {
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
    fn the_users_servers_are_off_and_ours_stays() {
        let opts = opts(None);
        let mut params = json!({});
        let read = json!({"config": {"mcp_servers": {
            "openremote": {}, "github": {}, "my-db_2": {"command": "x"},
        }}});
        turn_off_servers(&mut params, &read, &opts).unwrap();
        assert_eq!(
            params["config"],
            json!({"mcp_servers.github.enabled": false, "mcp_servers.my-db_2.enabled": false})
        );
        turn_off_servers(&mut params, &json!({"config": {}}), &opts).unwrap();
        // One that can't be named, and a Codex that says nothing, end the start.
        let odd = json!({"config": {"mcp_servers": {"a.b": {}}}});
        assert!(turn_off_servers(&mut params, &odd, &opts).is_err());
        assert!(turn_off_servers(&mut params, &json!({}), &opts).is_err());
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

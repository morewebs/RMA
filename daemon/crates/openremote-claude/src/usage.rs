//! What is left of a Claude plan, asked of Claude Code itself: the `/usage`
//! numbers over its control wire. It renews its own login when that has run
//! out, so nothing here ever opens one, and no model runs.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use openremote_harness::paths::app_command;
use openremote_harness::{AccountLaunch, LineReader, Resolution, kill_tree};
use serde_json::{Value, json};
use tokio::io::{AsyncWriteExt, BufReader};

use crate::frames::{self, Frame};

/// The console gives up on the whole list of accounts after 20 seconds.
const LIMIT: Duration = Duration::from_secs(12);
const HELLO: &str = "or-hello";
const ASK: &str = "or-usage";

/// The answer's `subscription_type` and `rate_limits`. `account` is how an
/// added account starts, `cwd` a folder that is no project of the person's.
/// `None` when Claude Code is too old to be asked, or did not answer. Why is
/// not passed on: it can name the person.
pub async fn usage(
    resolution: &Resolution,
    account: Option<&AccountLaunch>,
    cwd: &Path,
) -> Option<Value> {
    let mut command = match resolution {
        Resolution::Executable(path) => app_command(path),
        Resolution::NodeScript { node, script } => {
            let mut command = app_command(node);
            command.arg(script);
            command
        }
        Resolution::Unavailable => return None,
    };
    if let Some(account) = account {
        command.args(&account.args);
    }
    // No settings, so no hooks run, and no MCP servers start.
    command
        .args(["--setting-sources", "", "--strict-mcp-config"])
        .args(["--output-format", "stream-json", "--verbose"])
        .args(["--input-format", "stream-json"])
        .current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    if let Some(account) = account {
        account.apply(&mut command);
    }
    #[cfg(windows)]
    command.creation_flags(openremote_harness::creation_flags());
    let mut child = command.spawn().ok()?;
    let mut stdin = child.stdin.take()?;
    let stdout = child.stdout.take()?;
    let answer = async {
        let ask = json!({
            "type": "control_request",
            "request_id": ASK,
            "request": {"subtype": "get_usage"},
        });
        let hello = frames::initialize_envelope(HELLO);
        stdin
            .write_all(format!("{hello}\n{ask}\n").as_bytes())
            .await
            .ok()?;
        stdin.flush().await.ok()?;
        let mut lines = LineReader::new(BufReader::new(stdout));
        while let Some(line) = lines.next_line().await.ok()? {
            if let Some(Frame::ControlResponse { response }) = frames::parse_frame(&line) {
                if response["request_id"] == ASK {
                    return reported(&response);
                }
            }
        }
        None
    };
    let answer = tokio::time::timeout(LIMIT, answer).await.ok().flatten();
    kill_tree(&mut child).await;
    answer
}

/// Only the plan and its limits. The rest of the answer tells how the person
/// works, which nobody asked for.
fn reported(response: &Value) -> Option<Value> {
    let body = &response["response"];
    (response["subtype"] == "success" && body["rate_limits"].is_object()).then(|| {
        json!({
            "subscription_type": body["subscription_type"],
            "rate_limits": body["rate_limits"],
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_plan_and_its_limits_are_kept() {
        let answer = json!({"subtype": "success", "request_id": ASK, "response": {
            "subscription_type": "team",
            "rate_limits": {"five_hour": {"utilization": 9}},
            "behaviors": {"day": "private"},
        }});
        let kept = reported(&answer).unwrap();
        assert_eq!(kept["subscription_type"], "team");
        assert_eq!(kept["rate_limits"]["five_hour"]["utilization"], 9);
        assert!(!kept.to_string().contains("private"));
    }

    #[test]
    fn a_refusal_or_a_sign_in_without_limits_is_no_answer() {
        for answer in [
            json!({"subtype": "error", "error": "Unsupported control request"}),
            json!({"subtype": "success", "response": {"rate_limits": null}}),
            json!({"subtype": "success", "response": {}}),
        ] {
            assert_eq!(reported(&answer), None, "{answer}");
        }
    }
}

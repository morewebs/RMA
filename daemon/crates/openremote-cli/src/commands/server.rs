//! `rma-cli server`: a chat sets up a server over SSH.
//!
//! It is in no command list, no help and no MCP tool: a chat hears of it in a
//! few words once the user lets chats add servers (Settings > Context), and
//! reads the rest here. So everything, the help too, asks the daemon first
//! whether this chat may.

use std::io::Write;

use clap::{Parser, Subcommand};
use serde_json::{Value, json};

use crate::client::{ClientError, DaemonClient, encode_segment};
use crate::config::{CliConfig, ENV_CHAT_ID, ENV_RMA_CHAT_ID, EnvLookup};

const UNAVAILABLE: &str = "this chat cannot add servers. The user can allow it in RMA, in Settings > Context (Add servers)";
const GONE: &str = "that setup is gone: it was cancelled or replaced, or RMA restarted. Do not take it for finished. The user can look in Machines in RMA";

#[derive(Parser)]
#[command(
    name = "rma-cli server",
    bin_name = "rma-cli server",
    about = "Set up a server of the user's as an RMA machine",
    disable_help_subcommand = true
)]
struct ServerCli {
    #[command(subcommand)]
    command: ServerCommand,
}

#[derive(Subcommand)]
enum ServerCommand {
    /// Install RMA on a server over SSH and add it to the user's machines
    #[command(after_help = "\
Example: rma-cli server add deploy@web.example.com --app claude

Before you run it:
- Use a host the user named. Do not look for hosts or guess one.
- This computer must reach it with `ssh <host>` without a password prompt.
- RMA must be signed in to the user's RMA Cloud on this computer.

It prints an id and returns at once. Follow it with: rma-cli server status <id>")]
    Add {
        /// user@host, user@host:port, or a name in the SSH config
        host: String,
        /// An App to install there too, such as claude or codex (repeatable)
        #[arg(long = "app", value_name = "ID")]
        apps: Vec<String>,
    },
    /// Say how a setup is going
    Status {
        /// The id that `server add` printed
        #[arg(value_parser = an_id)]
        id: String,
    },
}

fn an_id(said: &str) -> Result<String, String> {
    let right = said.len() == 36 && said.chars().all(|c| c.is_ascii_hexdigit() || c == '-');
    right
        .then(|| said.to_string())
        .ok_or_else(|| "that is not an id `server add` printed".into())
}

/// `args` are those after `server`. Returns the exit code.
pub async fn run(
    bin_name: &str,
    args: &[String],
    env: &EnvLookup,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> u8 {
    let mut fail = |code: u8, why: &str| {
        let _ = writeln!(stderr, "{bin_name}: {why}");
        code
    };
    let Some(chat) = env.get_first(&[ENV_RMA_CHAT_ID, ENV_CHAT_ID]) else {
        return fail(3, "`server` works in a chat of RMA's only");
    };
    // The daemon of this chat, whatever address the environment names for
    // other commands. It runs, or there would be no chat.
    let data_dir = env.default_data_dir();
    let nothing = EnvLookup::from_pairs([]);
    let config = match CliConfig::resolve(None, None, Some(&data_dir), &nothing, true) {
        Ok(config) => config,
        Err(err) => return fail(1, &err.to_string()),
    };
    let client = DaemonClient::new(config);
    let of_chat = format!("/machine-setup/agent/{}", encode_segment(&chat));

    match client.get(&format!("{of_chat}/available")).await {
        Ok(said) if said["available"] == true => {}
        Ok(_) | Err(ClientError::HttpStatus { status: 404, .. }) => return fail(3, UNAVAILABLE),
        Err(err) => return fail(err.exit_code(), &words(&err)),
    }

    let argv = std::iter::once("rma-cli server").chain(args.iter().map(String::as_str));
    let parsed = match ServerCli::try_parse_from(argv) {
        Ok(parsed) => parsed,
        Err(err) => {
            use clap::error::ErrorKind;
            let help = matches!(
                err.kind(),
                ErrorKind::DisplayHelp | ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand
            );
            if help {
                let _ = write!(stdout, "{err}");
                return 0;
            }
            let _ = write!(stderr, "{err}");
            return 2;
        }
    };

    let run = match parsed.command {
        ServerCommand::Add { host, apps } => {
            let body = json!({ "host": host, "apps": apps });
            match client.post(&format!("{of_chat}/runs"), body).await {
                Err(ClientError::HttpStatus { status: 404, .. }) => return fail(3, UNAVAILABLE),
                run => run,
            }
        }
        ServerCommand::Status { id } => {
            let path = format!("{of_chat}/runs/{}", encode_segment(&id));
            match client.get(&path).await {
                Err(ClientError::HttpStatus { status: 404, .. }) => return fail(1, GONE),
                run => run,
            }
        }
    };
    match run {
        Ok(run) => {
            let (said, code) = report(&run);
            let _ = write!(stdout, "{said}");
            code
        }
        Err(err) => fail(err.exit_code(), &words(&err)),
    }
}

fn words(err: &ClientError) -> String {
    match err {
        ClientError::HttpStatus { message, .. } => message.clone(),
        other => other.to_string(),
    }
}

/// A run in words, with what to do next, and the exit code. Only `ready` is
/// called done, and only a run that ended badly is a failure.
fn report(run: &Value) -> (String, u8) {
    let text = |name: &str| run[name].as_str().unwrap_or_default();
    let (id, host, state) = (text("id"), text("host"), text("state"));
    let (next, code) = match state {
        "ready" => (
            "Done: the server is one of the user's machines. An App that could not be installed does not stop this; Machines in RMA shows which are there".to_string(),
            0,
        ),
        "failed" => (remedy(text("problem")).to_string(), 1),
        "confirm_host" => (
            format!(
                "This host is new here. Ask the user to check its key and confirm it in Machines in RMA, then run: rma-cli server status {id}"
            ),
            0,
        ),
        _ => (
            format!("Not finished. Check again in five seconds: rma-cli server status {id}"),
            0,
        ),
    };
    let mut said = format!("id: {id}\nhost: {host}\nstate: {state}\n");
    if !text("problem").is_empty() {
        said.push_str(&format!("problem: {}\n", text("problem")));
    }
    said.push_str(&next);
    said.push('\n');
    (said, code)
}

fn remedy(problem: &str) -> &'static str {
    match problem {
        "key_changed" => {
            "Stop: the host's key is not the one this computer knows, so it may be another machine. Do not work around it. Tell the user"
        }
        "password" => {
            "The host asks for a password. The user has to set up an SSH key for it first"
        }
        "refused" => {
            "The host did not accept this computer's SSH keys. Ask the user which user or key is right"
        }
        "unreachable" => "The host did not answer. Check the address and port with the user",
        "unsupported" => "RMA does not run on that system",
        "sudo" => {
            "It needs an administrator on the host once. Machines in RMA shows the command for the user to run"
        }
        "not_running" => {
            "RMA was installed but did not come online. The user can look in Machines in RMA"
        }
        _ => "It did not work. Machines in RMA shows what the host said",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_ready_is_done_and_only_failed_fails() {
        for state in ["connecting", "installing", "joining", "apps", "a_new_one"] {
            let (said, code) = report(&json!({ "id": "x", "host": "web", "state": state }));
            assert_eq!(code, 0);
            assert!(said.contains("five seconds"), "{said}");
            assert!(!said.contains("Done"), "{said}");
        }
        let (said, _) = report(&json!({ "id": "x", "host": "web", "state": "confirm_host" }));
        assert!(said.contains("confirm it in Machines"), "{said}");
        let (said, code) = report(&json!({ "id": "x", "host": "web", "state": "ready" }));
        assert!(said.contains("Done") && code == 0, "{said}");
        let failed = |problem: Value| {
            report(&json!({ "id": "x", "host": "web", "state": "failed", "problem": problem }))
        };
        let (said, code) = failed(json!("key_changed"));
        assert!(said.contains("Stop") && code == 1, "{said}");
        let (said, code) = failed(Value::Null);
        assert!(said.contains("did not work") && code == 1, "{said}");
    }
}

//! What agents are told: the tool list and the text about this computer.

use std::path::Path;

use serde_json::{Value, json};

use crate::files::FileTools;
use crate::paths::{home_dir, show};
use crate::shell::{ShellProgram, system};
use crate::{Access, Computer, Description};

pub(crate) const TASK_OUTPUT: &str = "TaskOutput";
pub(crate) const TASK_STOP: &str = "TaskStop";
/// The most project folders named to an agent.
const PROJECTS: usize = 8;

pub(crate) fn describe(computer: &Computer, access: Access, shell: &ShellProgram) -> Description {
    Description {
        instructions: instructions(computer, access, shell),
        tools: tools(&computer.start_in, access, shell),
    }
}

/// The tools this level allows, in the order agents see them.
pub(crate) fn tools(start_in: &Path, access: Access, shell: &ShellProgram) -> Vec<Value> {
    let mut tools = FileTools::listings(start_in, access);
    if access >= Access::Full {
        tools.push(shell_tool(start_in, shell));
        tools.push(task_output(shell.tool()));
        tools.push(task_stop());
    }
    tools
}

/// The access a tool needs, or `None` when there is no such tool.
pub(crate) fn needs(tool: &str, shell: &ShellProgram) -> Option<Access> {
    match tool {
        "Write" | "Edit" => Some(Access::Edit),
        TASK_OUTPUT | TASK_STOP => Some(Access::Full),
        _ if tool == shell.tool() => Some(Access::Full),
        _ if FileTools::has(tool) => Some(Access::Read),
        _ => None,
    }
}

fn system_line() -> String {
    format!("{}, {}", system::name(), std::env::consts::ARCH)
}

fn home() -> String {
    home_dir().map_or_else(|| "unknown".into(), |home| show(&home))
}

fn instructions(computer: &Computer, access: Access, shell: &ShellProgram) -> String {
    let what = match access {
        Access::Read => "They read its real files.",
        Access::Edit => "They read and change its real files.",
        Access::Full => "They read and change its real files, and run commands there as the user.",
    };
    let mut text = format!(
        "These tools work on the user's own computer, \"{}\". {what} They do not reach any \
         sandbox or container you may have besides: what you make there does not exist here, and \
         the other way round. For work on the user's computer, use only these tools.\n\n\
         System: {}\n",
        computer.name,
        system_line()
    );
    if access >= Access::Full {
        text.push_str(&format!("Shell: {}\n", shell.name()));
    }
    text.push_str(&format!(
        "Home folder: {}\nStart folder: {} (relative paths and commands begin here)\n\
         Today's date: {}\n",
        home(),
        show(&computer.start_in),
        system::today()
    ));
    if !computer.projects.is_empty() {
        text.push_str("\nProjects the user worked on recently:\n");
        for project in computer.projects.iter().take(PROJECTS) {
            text.push_str(&format!("- {}\n", show(project)));
        }
    }
    text.push_str(
        "\nWhen you start to work in a folder, call OpenProject with it first. It gives you the \
         project's own instructions, its git state and its layout.",
    );
    text
}

fn shell_tool(start_in: &Path, shell: &ShellProgram) -> Value {
    let name = shell.tool();
    let hint = shell_hint(shell);
    let slower = "A command that is not done after 45 seconds goes on as a task, and you get its \
                  output so far and a task_id for TaskOutput and TaskStop.";
    json!({
        "name": name,
        "title": "Run a command",
        "description": format!(
            "Runs a command on the user's computer, as the user, and returns its output.\n\n\
             System: {}. Shell: {}. Home: {}. Start folder: {}.\n\n\
             - Every call is a new shell in the start folder. Set cwd to work somewhere else; a cd \
             or a variable does not last until the next call.\n\
             - {slower}\n\
             - Start servers and watchers with run_in_background and end them with {TASK_STOP}, \
             which ends everything they started. Never end programs by name (taskkill /IM, \
             pkill, killall, Stop-Process -Name): the user's own run under the same names.\n\
             - Nothing can be typed into a command, so pass flags like --yes.\n\
             - For files, prefer Read, Edit, Write, Glob and Grep to commands.{hint}",
            system_line(),
            shell.name(),
            home(),
            show(start_in)
        ),
        "inputSchema": {
            "type": "object",
            "properties": {
                "command": { "type": "string", "description": "The command to run" },
                "cwd": {
                    "type": "string",
                    "description": "The folder to run it in. Default: the start folder"
                },
                "timeout": {
                    "type": "integer",
                    "minimum": 1,
                    "description": "Stop the command after this many milliseconds. Default: no limit"
                },
                "run_in_background": {
                    "type": "boolean",
                    "description": "Return at once with a task_id while the command goes on"
                },
                "description": {
                    "type": "string",
                    "description": "What the command does, in a few words"
                }
            },
            "required": ["command"]
        },
        "annotations": hints("Run a command", false, true, false, true)
    })
}

#[cfg(unix)]
fn shell_hint(_: &ShellProgram) -> &'static str {
    ""
}

#[cfg(windows)]
fn shell_hint(shell: &ShellProgram) -> &'static str {
    use crate::shell::Kind;
    match shell.kind {
        Kind::GitBash => {
            "\n- This is bash on Windows: write paths as C:/folder/file, in quotes if they have \
             spaces, and send unwanted output to /dev/null.\
             \n- sed -i rewrites Windows line endings (CRLF) as LF. Add -b to keep them: sed -b -i."
        }
        Kind::Pwsh => "",
        Kind::WindowsPowerShell => {
            "\n- This PowerShell has no && or ||. Use ; or if ($?) { ... } instead.\
             \n- Error output is already part of the result, so leave out 2>&1: here it turns \
             the messages of programs into PowerShell errors."
        }
    }
}

fn task_output(shell_tool: &str) -> Value {
    json!({
        "name": TASK_OUTPUT,
        "title": "Read a task's output",
        "description": format!(
            "Returns what a command that {shell_tool} left running on the user's computer has \
             printed since you last asked, whether it still runs, and its exit code. Waits for new \
             output or the end, so there is no need to sleep between calls."
        ),
        "inputSchema": {
            "type": "object",
            "properties": {
                "task_id": { "type": "string", "description": format!("The task_id {shell_tool} gave") },
                "wait": {
                    "type": "integer",
                    "minimum": 0,
                    "maximum": 45,
                    "description": "The most seconds to wait. Default: 30"
                }
            },
            "required": ["task_id"]
        },
        "annotations": hints("Read a task's output", true, false, false, false)
    })
}

fn task_stop() -> Value {
    json!({
        "name": TASK_STOP,
        "title": "Stop a task",
        "description": "Ends a running task on the user's computer, with everything it started.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "task_id": { "type": "string", "description": "The task to end" }
            },
            "required": ["task_id"]
        },
        "annotations": hints("Stop a task", false, true, true, false)
    })
}

fn hints(title: &str, read_only: bool, destructive: bool, idempotent: bool, open: bool) -> Value {
    json!({
        "title": title,
        "readOnlyHint": read_only,
        "destructiveHint": destructive,
        "idempotentHint": idempotent,
        "openWorldHint": open
    })
}

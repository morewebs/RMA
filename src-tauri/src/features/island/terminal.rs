//! Starts an App in the person's own terminal, with the words they typed.

use std::path::Path;

/// The words travel here, never on a command line.
const PROMPT: &str = "RMA_ISLAND_PROMPT";

/// Only these two programs are ever started, never a name the page sent.
pub(super) fn program(app: &str) -> Option<&'static str> {
    match app {
        "claude" => Some("claude"),
        "codex" => Some("codex"),
        _ => None,
    }
}

/// One line that survives a batch file's second reading of its arguments: no
/// double quote to end it early, never an option, and the last space makes
/// PowerShell quote it and keeps a final backslash off the closing quote.
fn words(prompt: &str) -> String {
    let line = prompt
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace('"', "'");
    match line.as_str() {
        "" => line,
        text if text.starts_with('-') => format!(" {text} "),
        text => format!("{text} "),
    }
}

/// `Application` finds the `.exe` or `.cmd`, never npm's `.ps1`, which the
/// default execution policy refuses.
fn script(program: &str, has_words: bool) -> String {
    let run = format!("& (Get-Command {program} -CommandType Application -TotalCount 1)");
    if has_words {
        format!("$p = $env:{PROMPT}; Remove-Item Env:{PROMPT}; {run} $p")
    } else {
        run
    }
}

/// PowerShell's own way to take a script that no shell in between can read.
fn encoded(script: &str) -> String {
    use base64::Engine;
    let bytes: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

pub(super) fn usable(folder: &Path) -> bool {
    folder.is_absolute() && folder.is_dir()
}

#[cfg(windows)]
pub(super) fn launch(program: &str, folder: &Path, prompt: &str) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let words = words(prompt);
    let mut command = std::process::Command::new("cmd.exe");
    // `start` opens a console of its own, in the terminal Windows is set to use.
    command
        .args(["/d", "/c", "start"])
        // Only quoted is it the window's title; bare, it is the program.
        .raw_arg("\"RMA\"")
        .args(["powershell.exe", "-NoLogo", "-NoExit", "-EncodedCommand"])
        .arg(encoded(&script(program, !words.is_empty())))
        .current_dir(folder)
        .creation_flags(CREATE_NO_WINDOW);
    if !words.is_empty() {
        command.env(PROMPT, words);
    }
    let status = command.status()?;
    if status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other("the terminal did not start"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_two_known_apps_are_started() {
        assert_eq!(program("claude"), Some("claude"));
        assert_eq!(program("codex"), Some("codex"));
        assert_eq!(program("claude; calc"), None);
    }

    #[test]
    fn the_words_are_one_line_that_cannot_become_a_command_or_an_option() {
        assert_eq!(
            words("  fix\r\n the \"login\"  page "),
            "fix the 'login' page "
        );
        assert_eq!(words("--yolo"), " --yolo ");
        assert_eq!(words("a&calc"), "a&calc ");
        assert_eq!(words(r"look in C:\src\"), r"look in C:\src\ ");
        assert_eq!(words(" \n "), "");
    }

    #[test]
    fn the_words_are_never_in_the_script() {
        let with = script("claude", true);
        assert!(with.contains("$env:RMA_ISLAND_PROMPT"));
        assert!(with.ends_with("$p"));
        assert!(!script("codex", false).contains("$p"));
        assert_eq!(encoded("ab"), "YQBiAA==");
    }

    #[test]
    fn a_folder_has_to_be_whole_and_there() {
        assert!(usable(&std::env::temp_dir()));
        assert!(!usable(Path::new("src")));
        assert!(!usable(&std::env::temp_dir().join("rma-no-such-folder")));
    }
}

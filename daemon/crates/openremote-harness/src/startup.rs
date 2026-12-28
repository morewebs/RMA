//! Waiting for an App that serves to say it is ready, and saying why when it
//! ends instead.
//!
//! An App that cannot start explains itself wherever it likes: some on
//! stderr, some on stdout, and one that crashed nowhere at all. All three are
//! read here, so that a chat never fails without a reason.

use std::collections::VecDeque;
use std::process::ExitStatus;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, BufReader};
use tokio::process::{Child, ChildStderr, ChildStdout};

use crate::{DriverError, LineReader, without_ansi};

/// How many of its last lines are kept.
const LAST_LINES: usize = 12;
/// How much of what it said is shown.
const WORDS: usize = 600;
/// How long an App that closed its output may take to be gone, and how long
/// its stderr is read for. A child it left behind can hold either open.
const ENDING: Duration = Duration::from_secs(2);

/// Reads what the App prints until `ready` finds what it looks for in a line,
/// and hands the rest of stdout back. `silence` is the longest it may say
/// nothing. `app` is the name the user knows it by.
pub async fn until_ready<T>(
    app: &str,
    child: &mut Child,
    stdout: ChildStdout,
    stderr: &mut ChildStderr,
    silence: Duration,
    ready: impl Fn(&str) -> Option<T>,
) -> Result<(T, LineReader<BufReader<ChildStdout>>), DriverError> {
    let mut lines = LineReader::new(BufReader::new(stdout));
    let mut said = VecDeque::new();
    loop {
        match tokio::time::timeout(silence, lines.next_line()).await {
            Ok(line) => {
                let Some(line) = line? else { break };
                if let Some(found) = ready(&line) {
                    return Ok((found, lines));
                }
                if said.len() == LAST_LINES {
                    said.pop_front();
                }
                said.push_back(line);
            }
            Err(_) => {
                // Still running and still not ready. What it printed so far is
                // all there is to go by.
                let errors = read_for(stderr, Duration::from_millis(200)).await;
                return Err(DriverError::Start(sentence(
                    app,
                    &format!("it said nothing for {} seconds", silence.as_secs()),
                    &last_words(&errors, &said),
                )));
            }
        }
    }
    let (errors, status) = tokio::join!(
        read_for(stderr, ENDING),
        tokio::time::timeout(ENDING, child.wait())
    );
    let ending = match status {
        Ok(Ok(status)) => how_it_ended(status),
        _ => "it closed its output".to_string(),
    };
    Err(DriverError::Start(sentence(
        app,
        &ending,
        &last_words(&errors, &said),
    )))
}

/// Everything `from` has to say, or what it said by the time `limit` is over.
/// Only the end is kept of one that says a lot.
async fn read_for(from: &mut (impl AsyncRead + Unpin), limit: Duration) -> String {
    const KEPT: usize = 16 * 1024;
    let mut bytes = Vec::new();
    let _ = tokio::time::timeout(limit, async {
        let mut chunk = [0u8; 4096];
        while let Ok(count) = from.read(&mut chunk).await {
            if count == 0 {
                break;
            }
            bytes.extend_from_slice(&chunk[..count]);
            if bytes.len() > 2 * KEPT {
                bytes.drain(..bytes.len() - KEPT);
            }
        }
    })
    .await;
    String::from_utf8_lossy(&bytes).into_owned()
}

/// The end of what it said: stderr's when it used it, else stdout's.
fn last_words(errors: &str, said: &VecDeque<String>) -> String {
    let tidy = |lines: &mut dyn Iterator<Item = &str>| {
        let lines: Vec<String> = lines
            .map(|line| without_ansi(line).trim().to_string())
            .filter(|line| !line.is_empty())
            .collect();
        lines[lines.len().saturating_sub(LAST_LINES)..].join("\n")
    };
    let mut words = tidy(&mut errors.lines());
    if words.is_empty() {
        words = tidy(&mut said.iter().map(String::as_str));
    }
    let over = words.chars().count().saturating_sub(WORDS);
    if over > 0 {
        words = format!("...{}", words.chars().skip(over).collect::<String>());
    }
    words
}

/// `OpenCode could not start: it stopped with exit code 1.` and, on the lines
/// after it, what the App said. The console splits the two there.
fn sentence(app: &str, ending: &str, words: &str) -> String {
    let start = format!("{app} could not start: {ending}.");
    if words.is_empty() {
        start
    } else {
        format!("{start}\n{words}")
    }
}

fn how_it_ended(status: ExitStatus) -> String {
    #[cfg(unix)]
    if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(&status) {
        return signal_words(signal);
    }
    match status.code() {
        // What Windows gives a program that ran an instruction the processor
        // does not have, and one that touched memory it may not.
        #[cfg(windows)]
        Some(code) if code as u32 == 0xC000_001D => signal_words(4),
        #[cfg(windows)]
        Some(code) if code as u32 == 0xC000_0005 => signal_words(11),
        Some(code) => format!("it stopped with exit code {code}"),
        None => "it stopped".to_string(),
    }
}

/// The signals a program that cannot run dies of, in plain words. The numbers
/// are the same on Linux and macOS, but for the one that is left out.
fn signal_words(signal: i32) -> String {
    match signal {
        4 => "it crashed with an illegal instruction, so this build of it does not fit this computer's processor".into(),
        6 => "it crashed (signal 6, aborted)".into(),
        9 => "the system ended it (signal 9), which often means that memory ran out".into(),
        11 => "it crashed (signal 11, segmentation fault)".into(),
        other => format!("it was ended by signal {other}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(lines: &[&str]) -> VecDeque<String> {
        lines.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn stderr_is_what_it_said_and_stdout_when_that_is_empty() {
        let out = said(&["starting", "Error: the port is taken"]);
        assert_eq!(
            last_words("\u{1b}[31mno disk\u{1b}[0m\n\n", &out),
            "no disk"
        );
        assert_eq!(
            last_words(" \n", &out),
            "starting\nError: the port is taken"
        );
        assert_eq!(last_words("", &said(&[])), "");
    }

    #[test]
    fn only_the_end_of_a_long_story_is_kept() {
        let many: String = (0..100).map(|n| format!("line {n}\n")).collect();
        let words = last_words(&many, &said(&[]));
        assert!(words.starts_with("line 88\n") && words.ends_with("line 99"));
        let long = last_words(&"x".repeat(5000), &said(&[]));
        assert_eq!(long.chars().count(), WORDS + 3);
    }

    #[test]
    fn a_crash_is_named_and_an_exit_keeps_its_code() {
        assert!(signal_words(4).contains("illegal instruction"));
        assert!(signal_words(31).contains("signal 31"));
        assert_eq!(
            sentence("OpenCode", "it stopped with exit code 1", "no disk"),
            "OpenCode could not start: it stopped with exit code 1.\nno disk"
        );
        assert_eq!(
            sentence("OpenCode", "it stopped", ""),
            "OpenCode could not start: it stopped."
        );
    }

    #[cfg(unix)]
    async fn started(script: &str, silence: Duration) -> Result<String, DriverError> {
        use std::process::Stdio;
        let mut child = tokio::process::Command::new("/bin/sh")
            .args(["-c", script])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let mut stderr = child.stderr.take().unwrap();
        until_ready(
            "OpenCode",
            &mut child,
            stdout,
            &mut stderr,
            silence,
            |line| line.strip_prefix("ready ").map(String::from),
        )
        .await
        .map(|(found, _)| found)
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn an_app_that_ends_says_why_wherever_it_said_it() {
        let long = Duration::from_secs(20);
        assert_eq!(
            started("echo hello; echo ready 7", long).await.unwrap(),
            "7"
        );
        let why = async |script| started(script, long).await.unwrap_err().to_string();
        assert_eq!(
            why("echo 'Unexpected error'; exit 3").await,
            "OpenCode could not start: it stopped with exit code 3.\nUnexpected error"
        );
        assert_eq!(
            why("echo noise; echo 'no disk' >&2; exit 1").await,
            "OpenCode could not start: it stopped with exit code 1.\nno disk"
        );
        assert!(why("kill -ILL $$").await.contains("illegal instruction"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn an_app_that_never_gets_ready_shows_what_it_said_so_far() {
        let error = started(
            "echo 'waiting for a lock'; sleep 30",
            Duration::from_secs(2),
        )
        .await
        .unwrap_err()
        .to_string();
        assert_eq!(
            error,
            "OpenCode could not start: it said nothing for 2 seconds.\nwaiting for a lock"
        );
    }
}

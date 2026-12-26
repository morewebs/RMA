//! What an App says of the commands it runs, beside the tool calls that
//! started them. Only its own word counts: an App that says nothing about a
//! command it left running has no report here, and nothing is guessed.

/// One thing an App reported about its running commands. Every `id` is the
/// App's own; `call_id` is the tool call that started the command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TaskReport {
    Started(TaskStart),
    /// Everything that runs in the background now. What it leaves out is over.
    Background(Vec<TaskStart>),
    /// The agent no longer waits for this command.
    Left {
        id: String,
    },
    /// The end of what the command wrote so far.
    Tail {
        id: String,
        text: String,
    },
    Ended {
        id: String,
        outcome: TaskOutcome,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskStart {
    pub id: String,
    pub call_id: Option<String>,
    /// The App's words for what the command is for.
    pub title: Option<String>,
    pub command: Option<String>,
    /// Milliseconds since the epoch, where the App says.
    pub started: Option<i64>,
    /// The agent went on without waiting for it.
    pub background: bool,
    /// Whether the App ends this one command when asked.
    pub can_stop: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskOutcome {
    Completed,
    Failed,
    Stopped,
}

/// The App's answer about one task: the end of its output where that was the
/// question, or why it refused.
pub type TaskAnswer = tokio::sync::oneshot::Receiver<Result<String, String>>;

/// How much of a command's output is kept to find its last line in.
const TAIL: usize = 4096;
/// The longest line shown.
const LINE: usize = 240;

/// Add to a command's kept output, and drop the start of what grows too long.
pub fn keep_tail(kept: &mut String, more: &str) {
    kept.push_str(more);
    if kept.len() > TAIL {
        let mut cut = kept.len() - TAIL;
        while !kept.is_char_boundary(cut) {
            cut += 1;
        }
        kept.drain(..cut);
    }
}

/// The last line that says something. A progress bar redraws its line after
/// a carriage return, so what follows the return is the line.
pub fn last_line(output: &str) -> Option<String> {
    let line = output
        .rsplit(['\n', '\r'])
        .map(crate::without_ansi)
        .find(|line| !line.trim().is_empty())?;
    let line = line.trim();
    let mut shown: String = line.chars().take(LINE).collect();
    if shown.len() < line.len() {
        shown.push_str("...");
    }
    Some(shown)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_line_is_the_newest_that_says_something() {
        assert_eq!(last_line("one\ntwo\n\n").as_deref(), Some("two"));
        assert_eq!(last_line("10%\r20%\r30%").as_deref(), Some("30%"));
        assert_eq!(
            last_line("\u{1b}[32mready\u{1b}[0m\r\n").as_deref(),
            Some("ready")
        );
        assert_eq!(last_line(" \n\r\n"), None);
        assert_eq!(last_line(&"x".repeat(500)).unwrap().len(), LINE + 3);
    }

    #[test]
    fn only_the_end_of_the_output_is_kept() {
        let mut kept = String::new();
        for _ in 0..3000 {
            keep_tail(&mut kept, "é\n");
        }
        keep_tail(&mut kept, "last");
        assert!(kept.len() <= TAIL);
        assert_eq!(last_line(&kept).as_deref(), Some("last"));
    }
}

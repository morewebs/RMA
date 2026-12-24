//! What fills a running chat's context, asked of its App, and the size at
//! which the App summarizes on its own.

use std::time::Duration;

use openremote_core::{SessionId, SessionStatus};
use openremote_harness::context::ContextUsage;

use super::{Supervisor, SupervisorError};

/// An App that has not answered by now is one that will not.
const ANSWER_WAIT: Duration = Duration::from_secs(5);
/// How often, and for how long, a new size is looked for after it is set.
const CHANGE_CHECK: Duration = Duration::from_millis(150);
const CHANGE_CHECKS: usize = 20;

/// The sizes a chat may be told to summarize at. Claude Code itself takes
/// the model's own limit when that is smaller.
const AUTO_COMPACT_SIZES: std::ops::RangeInclusive<u64> = 100_000..=1_000_000;

impl Supervisor {
    /// `None` when the chat has no running App, or its App does not report
    /// this. Asking never starts one.
    pub async fn context_usage(
        &self,
        id: &SessionId,
    ) -> Result<Option<ContextUsage>, SupervisorError> {
        self.ensure_here(id)?;
        let Ok(entry) = self.entry(id).await else {
            return Ok(None);
        };
        // The driver is let go before the wait: a prompt or an interrupt
        // must not queue behind this answer.
        let asked = entry.driver.lock().await.ask_context().await?;
        let Some(answer) = asked else {
            return Ok(None);
        };
        Ok(tokio::time::timeout(ANSWER_WAIT, answer)
            .await
            .ok()
            .and_then(Result::ok))
    }

    /// Choose the size the App summarizes at, or `None` to let it pick, and
    /// answer with the reading that follows.
    pub async fn set_auto_compact(
        &self,
        id: &SessionId,
        size: Option<u64>,
    ) -> Result<Option<ContextUsage>, SupervisorError> {
        if size.is_some_and(|size| !AUTO_COMPACT_SIZES.contains(&size)) {
            return Err(SupervisorError::Harness(
                "choose a size from 100,000 to 1,000,000 tokens".into(),
            ));
        }
        let state = |usage: &ContextUsage| {
            let chosen = usage.auto_compact.as_ref().and_then(|auto| auto.chosen);
            (usage.window, chosen)
        };
        let before = self.context_usage(id).await?;
        if !before
            .as_ref()
            .and_then(|usage| usage.auto_compact.as_ref())
            .is_some_and(|auto| auto.can_change)
        {
            return Err(SupervisorError::Conflict(
                "this chat's App does not let RMA change when it summarizes".into(),
            ));
        }
        let entry = self.entry(id).await?;
        {
            let _order = entry.order.lock().await;
            // A chat nobody has written to yet is still starting, and takes it.
            if matches!(
                self.session(id)?.status,
                SessionStatus::Working | SessionStatus::Waiting
            ) {
                return Err(SupervisorError::Conflict(
                    "wait for this reply to finish, then change it".into(),
                ));
            }
            entry.driver.lock().await.set_auto_compact(size).await?;
        }
        // The App answers questions while it still works through what was
        // written to it, so the first reading can be the old one.
        let mut latest = None;
        for _ in 0..CHANGE_CHECKS {
            tokio::time::sleep(CHANGE_CHECK).await;
            latest = self.context_usage(id).await?;
            // A model smaller than the size keeps its own limit, so a
            // reading that changed at all counts too.
            let now = latest.as_ref().map(state);
            if now.is_some_and(|(_, chosen)| chosen == size) || now != before.as_ref().map(state) {
                break;
            }
        }
        Ok(latest)
    }
}

//! Questions a person closed by sending something else.
//!
//! "Dismiss and send" stops the turn that asks. Whether the App then takes its
//! question back or the turn just ends, the chat's record says that a person
//! closed it, not the App.

use super::*;
use openremote_core::events::ClosedBy;

impl Supervisor {
    /// Whether a message that dismisses the open questions waits for this
    /// chat's turn to stop. Only such a message has somebody to answer to.
    fn dismissing(&self, id: &SessionId) -> bool {
        lock_recovering(&self.steer_next)
            .get(id)
            .is_some_and(|steered| steered.delivered.is_some())
    }

    pub(super) fn dismissed_by(&self, id: &SessionId, closed: &Decision) -> Option<ClosedBy> {
        (is_own_question(closed) && self.dismissing(id)).then_some(ClosedBy::Person)
    }

    /// The questions still open as a dismissed turn ends, closed. An App that
    /// takes back nothing leaves them to the turn's end, which names no one.
    pub(super) fn close_dismissed(&self, id: &SessionId) -> Vec<EventPayload> {
        if !self.dismissing(id) {
            return Vec::new();
        }
        self.decisions(id)
            .iter()
            .filter(|decision| {
                decision.state == DecisionState::Pending && is_own_question(decision)
            })
            .map(|decision| EventPayload::DecisionRetired {
                decision_id: decision.id,
                by: Some(ClosedBy::Person),
            })
            .collect()
    }
}

/// A subagent's question outlives the turn, so sending does not close it.
fn is_own_question(decision: &Decision) -> bool {
    decision.kind == openremote_core::DecisionKind::Question && !decision.from_subagent()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_record_says_who_closed_a_question() {
        let decision_id = openremote_core::DecisionId::new();
        let line =
            |by| serde_json::to_value(EventPayload::DecisionRetired { decision_id, by }).unwrap();
        assert_eq!(line(Some(ClosedBy::Person))["by"], "person");
        assert!(line(None).get("by").is_none());
        let read = |by: Value| {
            let mut event = line(None);
            event["by"] = by;
            match serde_json::from_value(event).unwrap() {
                EventPayload::DecisionRetired { by, .. } => by,
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(read("person".into()), Some(ClosedBy::Person));
        assert_eq!(read("a later closer".into()), Some(ClosedBy::Unknown));
    }
}

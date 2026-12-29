//! Before an agent uses another machine for the first time, the user is asked
//! in that agent's chat. The answer holds for every agent of this computer,
//! and can be changed in Settings > Worker chats.

use std::time::Duration;

use openremote_core::model::DecisionOption;
use openremote_core::{
    Decision, DecisionId, DecisionKind, DecisionState, DeviceId, EventPayload, SessionId,
    SessionStatus, now_ms,
};
use serde_json::{Map, Value, json};

use super::super::STOPPED_BEFORE_START;
use super::FarMachine;
use crate::supervisor::{Supervisor, SupervisorError};

/// What the reference of such a question begins with. The machine's id follows.
const ASKS: &str = "rma-machine:";
const ALLOW: &str = "allow";
const DENY: &str = "deny";
const LOOK_AGAIN: Duration = Duration::from_millis(500);

/// The machine a question is about. None: the chat's App asked it.
pub(in crate::supervisor) fn machine_asked(decision: &Decision) -> Option<DeviceId> {
    let machine = decision.harness_ref.as_deref()?.strip_prefix(ASKS)?;
    // An App chooses its own references. Only RMA puts the machine beside it.
    let named = decision.harness_request["openremote_machine"]["id"].as_str()?;
    (named == machine).then(|| DeviceId::parse(machine))?
}

fn not_allowed(name: &str) -> String {
    format!(
        "The user does not allow agents to start workers on {name} (Settings > Worker chats). Start the worker on this machine, or do the work yourself."
    )
}

impl Supervisor {
    /// Comes back once the user allows workers on `machine`, or with why there
    /// are none. `began` is when the start that waits for it began.
    pub(super) async fn may_use(
        &self,
        lead: &SessionId,
        machine: &FarMachine,
        private: bool,
        began: u64,
    ) -> Result<(), String> {
        let name = &machine.name;
        let mut asked = false;
        loop {
            let answer = self.machine_answer(&machine.id);
            let over = self.branch_stopped_since(lead, began)
                || self.session(lead).map_or(true, |s| !s.status.is_alive());
            if over || answer.is_some() {
                self.close_machine_question(lead, &machine.id).await;
            }
            if over {
                return Err(STOPPED_BEFORE_START.into());
            }
            match answer {
                Some(true) => return Ok(()),
                Some(false) => return Err(not_allowed(name)),
                None if self.machine_question(lead, &machine.id).is_some() => asked = true,
                None if asked => {
                    return Err(format!(
                        "The user closed the question whether agents may start workers on {name}, so none was started there."
                    ));
                }
                None => {
                    self.ask_for_machine(lead, machine, private)
                        .await
                        .map_err(|e| format!("The user could not be asked about {name}: {e}"))?;
                    asked = true;
                }
            }
            tokio::time::sleep(LOOK_AGAIN).await;
        }
    }

    /// What the user said about workers on a machine, once they did.
    pub(in super::super) fn machine_answer(&self, machine: &DeviceId) -> Option<bool> {
        let settings = self.team_settings();
        settings.machines.get(&machine.to_string()).copied()
    }

    fn machine_question(&self, chat: &SessionId, machine: &DeviceId) -> Option<Decision> {
        self.decisions(chat)
            .into_iter()
            .find(|d| d.state == DecisionState::Pending && machine_asked(d) == Some(*machine))
    }

    async fn ask_for_machine(
        &self,
        chat: &SessionId,
        machine: &FarMachine,
        private: bool,
    ) -> Result<(), SupervisorError> {
        let order = self.order_of(chat).await;
        let _guard = match &order {
            Some(order) => Some(order.lock().await),
            None => None,
        };
        // Another start of this chat may have asked meanwhile.
        if self.machine_question(chat, &machine.id).is_some() {
            return Ok(());
        }
        let name = &machine.name;
        let mut about = format!(
            "The worker gets this project's committed files on {name}, and runs there with the permission workers have here. Its work comes back as a branch. This holds for every agent on this computer."
        );
        if private {
            about.push_str(" Chats on another machine are in Cloud, so all your devices show it.");
        }
        let decision = Decision {
            id: DecisionId::new(),
            session_id: *chat,
            turn: self.current_turn(chat),
            kind: DecisionKind::Approval,
            state: DecisionState::Pending,
            harness_request: json!({
                // It outlasts the turn, as a subagent's question does: the
                // start goes on without its caller.
                "openremote_from_subagent": true,
                "openremote_machine": {"id": machine.id, "name": name},
                "title": format!("Let agents start workers on {name}?"),
                "description": about,
            }),
            harness_ref: Some(format!("{ASKS}{}", machine.id)),
            tool_name: None,
            options: vec![
                DecisionOption {
                    id: ALLOW.into(),
                    label: "Allow".into(),
                },
                DecisionOption {
                    id: DENY.into(),
                    label: "Don't allow".into(),
                },
            ],
            created_at: now_ms(),
            answer: None,
        };
        self.emit_all(
            chat,
            vec![
                EventPayload::DecisionRequested { decision },
                EventPayload::SessionStatusChanged {
                    status: SessionStatus::Waiting,
                    reason: None,
                },
            ],
        )?;
        Ok(())
    }

    /// Another chat's answer settled it, or nobody waits for it any more.
    async fn close_machine_question(&self, chat: &SessionId, machine: &DeviceId) {
        if self.machine_question(chat, machine).is_none() {
            return;
        }
        let order = self.order_of(chat).await;
        let _guard = match &order {
            Some(order) => Some(order.lock().await),
            None => None,
        };
        if let Err(err) = self.close_request(chat, &format!("{ASKS}{machine}")) {
            eprintln!("session {chat}: could not close a question about a machine: {err}");
        }
    }

    /// Keeps the user's answer to such a question.
    pub(in crate::supervisor) fn machine_answered(
        &self,
        machine: &DeviceId,
        choice: &str,
    ) -> Result<(), SupervisorError> {
        let mut machines: Map<String, Value> = self
            .team_settings()
            .machines
            .into_iter()
            .map(|(id, allowed)| (id, json!(allowed)))
            .collect();
        machines.insert(machine.to_string(), json!(choice == ALLOW));
        let patch = Map::from_iter([("machines".to_string(), Value::Object(machines))]);
        self.change_team_settings(&patch).map(|_| ())
    }
}

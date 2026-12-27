//! What Muse asks the person: may a tool go on, and its own questions.
//!
//! A command of several parts (`a && b | c`) is approved part by part, under
//! one approval. Each part is a question of its own here, and an answer names
//! the part it was shown for, so a late click never allows the next one.
//! Muse mints the choices; the person sees them in its order and words.

use std::collections::HashMap;

use openremote_core::{DecisionKind, DecisionOption};
use openremote_harness::events::{ApprovalRequest, DecisionSpec};
use openremote_harness::question::{Response, decode, invalid};
use openremote_harness::{DriverError, DriverEvent};
use serde_json::{Value, json};

use crate::events::parsed;

const APPROVAL: &str = "approval/request";
const QUESTION: &str = "userInput/request";
/// The longest answer in the person's own words that Muse takes.
const FREE_TEXT: usize = 500;
/// How much of a rule fits on a choice.
const RULE: usize = 80;

/// What Muse waits for.
#[derive(Default)]
pub(crate) struct Asks {
    /// Each open approval: the part last shown, and what was said of it.
    approvals: HashMap<String, (String, Value)>,
    questions: Vec<String>,
}

fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|words| !words.trim().is_empty())
}

impl Asks {
    pub(crate) fn said(&mut self, method: &str, params: &Value) -> Vec<DriverEvent> {
        match method {
            // The request and its notification are the same question.
            APPROVAL | "approval/requested" => self.approval(params.clone()),
            "approval/updated" => {
                let known = text(params, "approvalId").and_then(|id| self.approvals.get(id));
                let Some((_, whole)) = known else {
                    return Vec::new();
                };
                let mut whole = whole.clone();
                for key in ["availableChoices", "currentRequirementId", "subject"] {
                    if let Some(value) = params.get(key) {
                        whole[key] = value.clone();
                    }
                }
                self.approval(whole)
            }
            "approval/resolved" => text(params, "approvalId")
                .and_then(|id| self.approvals.remove(id))
                .map(|(shown, _)| DriverEvent::DecisionClosed { harness_ref: shown })
                .into_iter()
                .collect(),
            QUESTION | "userInput/requested" => {
                let Some(id) = text(params, "userInputId") else {
                    return Vec::new();
                };
                if self.questions.iter().any(|known| known == id) {
                    return Vec::new();
                }
                self.questions.push(id.to_string());
                vec![DriverEvent::ApprovalRequested {
                    approval: question(id, params),
                }]
            }
            "userInput/settled" => {
                let Some(id) = text(params, "userInputId") else {
                    return Vec::new();
                };
                self.questions.retain(|known| known != id);
                vec![DriverEvent::DecisionClosed {
                    harness_ref: id.to_string(),
                }]
            }
            _ => Vec::new(),
        }
    }

    fn approval(&mut self, params: Value) -> Vec<DriverEvent> {
        let Some(id) = text(&params, "approvalId").map(String::from) else {
            return Vec::new();
        };
        let shown = part(&id, &params);
        let before = self
            .approvals
            .insert(id, (shown.clone(), params.clone()))
            .map(|(before, _)| before);
        if before.as_ref() == Some(&shown) {
            return Vec::new();
        }
        let mut told: Vec<DriverEvent> = before
            .map(|harness_ref| DriverEvent::DecisionClosed { harness_ref })
            .into_iter()
            .collect();
        told.push(DriverEvent::ApprovalRequested {
            approval: approval(shown, params),
        });
        told
    }
}

/// The part of an approval that is asked now.
fn part(id: &str, params: &Value) -> String {
    let index = params.pointer("/currentRequirementId/sourceIndex");
    format!("{id}#{}", index.and_then(Value::as_u64).unwrap_or(0))
}

fn approval(harness_ref: String, params: Value) -> ApprovalRequest {
    let tool = text(&params, "toolName")
        .or_else(|| text(&params["subject"], "toolName"))
        .unwrap_or("tool")
        .to_string();
    let input = asked_input(&params);
    let summary = ["command", "path", "host", "target"]
        .into_iter()
        .find_map(|key| text(&input, key))
        .map(String::from);
    let choices = params["availableChoices"].as_array();
    let options = choices
        .into_iter()
        .flatten()
        .filter_map(|choice| {
            Some(DecisionOption {
                id: text(choice, "choiceId")?.to_string(),
                label: label(choice),
            })
        })
        .collect();
    let mut request = params;
    request["method"] = json!(APPROVAL);
    request["tool_name"] = json!(tool);
    request["input"] = input;
    // A subagent can outlive the turn that started it.
    if request
        .get("subagentOrigin")
        .is_some_and(|origin| !origin.is_null())
    {
        request["openremote_from_subagent"] = json!(true);
    }
    ApprovalRequest {
        harness_ref,
        request,
        spec: DecisionSpec {
            kind: DecisionKind::Approval,
            options,
            tool_name: Some(tool),
            summary,
            interrupts_turn: Vec::new(),
        },
    }
}

/// What the tool was called with, and what Muse says it is about.
fn asked_input(params: &Value) -> Value {
    let subject = &params["subject"];
    let mut input = parsed(params["rawArgs"].as_str().unwrap_or_default());
    for key in [
        "command", "path", "access", "host", "port", "protocol", "target",
    ] {
        if let Some(value) = subject.get(key).filter(|value| !value.is_null()) {
            input[key] = value.clone();
        }
    }
    let parts = subject["stages"].as_array().map_or(0, Vec::len);
    let mut notes = Vec::new();
    if parts > 1 {
        let at = params
            .pointer("/currentRequirementId/sourceIndex")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let words = usize::try_from(at)
            .ok()
            .and_then(|at| subject.pointer(&format!("/stages/{at}/argv")))
            .and_then(Value::as_array)
            .map(|argv| {
                let words: Vec<&str> = argv.iter().filter_map(Value::as_str).collect();
                words.join(" ")
            })
            .unwrap_or_default();
        notes.push(format!("Part {} of {parts}: {words}", at + 1));
    }
    if let Some(reason) = text(params, "reviewerReason") {
        notes.push(reason.to_string());
    }
    if !notes.is_empty() {
        input["description"] = json!(notes.join(". "));
    }
    input
}

/// Muse's words for a choice, with the rule it would leave behind.
fn label(choice: &Value) -> String {
    let words = text(choice, "label").unwrap_or("Choose");
    match text(choice, "rulePreview") {
        Some(rule) => {
            let mut shown: String = rule.chars().take(RULE).collect();
            if shown.len() < rule.len() {
                shown.push_str("...");
            }
            format!("{words}: {shown}")
        }
        None => words.to_string(),
    }
}

fn question(id: &str, params: &Value) -> ApprovalRequest {
    let mut request = params.clone();
    let questions: Vec<Value> = params["questions"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|question| {
            let mut question = question.clone();
            question["multiple"] =
                json!(question.pointer("/selection/mode") == Some(&json!("multiple")));
            question
        })
        .collect();
    let first = questions.first().cloned().unwrap_or(Value::Null);
    let options = first["options"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|option| text(option, "label"))
        .map(|label| DecisionOption {
            id: label.into(),
            label: label.into(),
        })
        .collect();
    let tool = text(params, "toolName").unwrap_or("request_user_input");
    request["questions"] = json!(questions);
    request["input"] = json!({"questions": questions});
    request["method"] = json!(QUESTION);
    request["tool_name"] = json!(tool);
    request["openremote_question_v1"] = json!(true);
    ApprovalRequest {
        harness_ref: id.to_string(),
        spec: DecisionSpec {
            kind: DecisionKind::Question,
            options,
            tool_name: Some(tool.to_string()),
            summary: text(&first, "question").map(String::from),
            interrupts_turn: Vec::new(),
        },
        request,
    }
}

/// The choice that lets this one call go on and nothing after it.
pub fn one_time_yes(request: &Value) -> Option<&str> {
    request["availableChoices"]
        .as_array()?
        .iter()
        .find(|choice| choice["decision"] == "approved" && choice["scope"] == "once")
        .and_then(|choice| text(choice, "choiceId"))
}

/// Whether a choice allows more than the one call it was shown for.
pub fn grants_more(choice: &str, request: &Value) -> bool {
    request["availableChoices"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|offered| offered["choiceId"] == choice)
        .is_some_and(|offered| {
            matches!(
                offered["decision"].as_str(),
                Some("approvedForSession" | "approvedPolicyAmendment")
            )
        })
}

/// The call that carries an answer: its method and parameters, all but the
/// command's own id.
pub(crate) fn decision(
    choice: &str,
    request: &Value,
) -> Result<(&'static str, Value), DriverError> {
    let session = &request["sessionId"];
    if request["method"] != QUESTION {
        let offered = request["availableChoices"]
            .as_array()
            .is_some_and(|all| all.iter().any(|offered| offered["choiceId"] == choice));
        if !offered {
            return Err(DriverError::Protocol(
                "Muse Code did not offer that choice".into(),
            ));
        }
        return Ok((
            "approval/decide",
            json!({
                "sessionId": session,
                "approvalId": request["approvalId"],
                "requirementId": request["currentRequirementId"],
                "choiceId": choice,
            }),
        ));
    }
    let id = &request["userInputId"];
    let groups = match decode(choice)? {
        Some(Response::Answers { answers }) => answers,
        Some(Response::Skip { .. }) => {
            return Ok((
                "userInput/cancel",
                json!({"sessionId": session, "userInputId": id}),
            ));
        }
        Some(Response::Text { .. }) => return Err(invalid()),
        // An older client answers with the one label it picked.
        None => vec![vec![choice.to_string()]],
    };
    let questions = request["questions"].as_array().ok_or_else(invalid)?;
    if groups.len() != questions.len() {
        return Err(invalid());
    }
    let answers = questions
        .iter()
        .zip(groups)
        .map(|(question, picked)| answer(question, &picked))
        .collect::<Result<Vec<Value>, DriverError>>()?;
    Ok((
        "userInput/answer",
        json!({"sessionId": session, "userInputId": id, "answers": answers}),
    ))
}

fn answer(question: &Value, picked: &[String]) -> Result<Value, DriverError> {
    let mut answer = json!({"questionId": text(question, "id").ok_or_else(invalid)?});
    let offered = |label: &String| {
        question["options"].as_array().is_some_and(|options| {
            options
                .iter()
                .any(|option| option["label"] == label.as_str())
        })
    };
    let multiple = question.pointer("/selection/mode") == Some(&json!("multiple"));
    match picked {
        [] => return Err(invalid()),
        [one] if !multiple && offered(one) => answer["selectedLabel"] = json!(one),
        all if multiple && all.iter().all(offered) => answer["selectedLabels"] = json!(all),
        // Words of the person's own take the place of a choice.
        all if multiple || all.len() == 1 => {
            let words = all.join(", ");
            if words.chars().count() > FREE_TEXT {
                return Err(DriverError::Harness(format!(
                    "Muse Code takes an answer of up to {FREE_TEXT} characters. Shorten it"
                )));
            }
            answer["freeText"] = json!(words);
        }
        _ => return Err(invalid()),
    }
    Ok(answer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use openremote_core::model::QuestionReply;
    use openremote_harness::question::encode;

    fn write_file() -> Value {
        json!({"sessionId": "s", "approvalId": "e1", "turnId": "1", "itemId": "t",
            "toolCallId": "call_9f21", "toolName": "write_file",
            "rawArgs": "{\"path\":\"Cargo.toml\"}",
            "subject": {"kind": "fileAccess", "toolName": "write_file", "access": "write"},
            "currentRequirementId": {"approvalId": "e1", "sourceIndex": 0},
            "availableChoices": [
                {"choiceId": "allow_once", "label": "Allow once", "decision": "approved", "scope": "once"},
                {"choiceId": "allow_session", "label": "Allow for this session",
                    "decision": "approvedForSession", "scope": "session",
                    "rulePreview": "write /home/me/src/proj/Cargo.toml"},
                {"choiceId": "abort", "label": "Reject", "decision": "abort", "scope": "once",
                    "acceptsFeedback": true}],
            "protectedWrite": false, "judgeEscalated": false})
    }

    fn only(mut told: Vec<DriverEvent>) -> ApprovalRequest {
        assert_eq!(told.len(), 1, "{told:?}");
        match told.remove(0) {
            DriverEvent::ApprovalRequested { approval } => approval,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn muses_own_choices_are_offered_in_its_order_and_words() {
        let asked = only(Asks::default().said("approval/requested", &write_file()));
        let options: Vec<(&str, &str)> = asked
            .spec
            .options
            .iter()
            .map(|option| (option.id.as_str(), option.label.as_str()))
            .collect();
        assert_eq!(
            options,
            [
                ("allow_once", "Allow once"),
                (
                    "allow_session",
                    "Allow for this session: write /home/me/src/proj/Cargo.toml"
                ),
                ("abort", "Reject"),
            ]
        );
        assert_eq!(asked.spec.tool_name.as_deref(), Some("write_file"));
        assert_eq!(asked.request["input"]["path"], "Cargo.toml");
        assert_eq!(one_time_yes(&asked.request), Some("allow_once"));
        assert!(grants_more("allow_session", &asked.request));
        assert!(!grants_more("allow_once", &asked.request));
        assert!(!grants_more("abort", &asked.request));
    }

    #[test]
    fn the_request_and_its_notification_are_one_card() {
        let mut asks = Asks::default();
        assert_eq!(asks.said("approval/requested", &write_file()).len(), 1);
        assert!(asks.said(APPROVAL, &write_file()).is_empty());
        let resolved = json!({"sessionId": "s", "approvalId": "e1", "decision": "approved"});
        assert!(matches!(
            asks.said("approval/resolved", &resolved).as_slice(),
            [DriverEvent::DecisionClosed { harness_ref }] if harness_ref == "e1#0"
        ));
        assert!(asks.said("approval/resolved", &resolved).is_empty());
    }

    #[test]
    fn a_second_stage_is_a_new_question() {
        let mut asks = Asks::default();
        let mut first = write_file();
        first["toolName"] = json!("bash");
        first["rawArgs"] = json!("{\"command\":\"npm ci && npm test\"}");
        first["subject"] = json!({"kind": "shell", "command": "npm ci && npm test",
            "stages": [{"argv": ["npm", "ci"]}, {"argv": ["npm", "test"]}]});
        let asked = only(asks.said(APPROVAL, &first));
        assert_eq!(asked.spec.summary.as_deref(), Some("npm ci && npm test"));
        assert_eq!(asked.request["input"]["description"], "Part 1 of 2: npm ci");
        let update = json!({"sessionId": "s", "approvalId": "e1",
            "availableChoices": first["availableChoices"], "subject": first["subject"],
            "currentRequirementId": {"approvalId": "e1", "sourceIndex": 1},
            "change": {"kind": "stageResolved"}});
        let told = asks.said("approval/updated", &update);
        let [
            DriverEvent::DecisionClosed { harness_ref },
            DriverEvent::ApprovalRequested { approval },
        ] = told.as_slice()
        else {
            panic!("{told:?}");
        };
        assert_eq!(harness_ref, "e1#0");
        assert_eq!(approval.harness_ref, "e1#1");
        assert_eq!(
            approval.request["input"]["description"],
            "Part 2 of 2: npm test"
        );
        // Muse sends the request itself again for the new part.
        first["currentRequirementId"]["sourceIndex"] = json!(1);
        assert!(asks.said(APPROVAL, &first).is_empty());
        // The answer names the part it was shown for.
        let (method, params) = decision("allow_once", &approval.request).unwrap();
        assert_eq!(method, "approval/decide");
        assert_eq!(params["requirementId"]["sourceIndex"], 1);
        assert_eq!(params["choiceId"], "allow_once");
        assert!(decision("allow_always", &approval.request).is_err());
    }

    #[test]
    fn an_unknown_subject_is_shown_with_its_tool_and_arguments() {
        let mut odd = write_file();
        odd["toolName"] = json!("teleport");
        odd["rawArgs"] = json!("{\"to\":\"Mars\"}");
        odd["subject"] = json!({"kind": "teleportation"});
        odd["subagentOrigin"] =
            json!({"subagentId": "a", "childSessionId": "c", "childRunId": "r"});
        let asked = only(Asks::default().said(APPROVAL, &odd));
        assert_eq!(asked.spec.tool_name.as_deref(), Some("teleport"));
        assert_eq!(asked.request["input"]["to"], "Mars");
        assert_eq!(asked.request["openremote_from_subagent"], true);
        assert_eq!(asked.spec.options.len(), 3);
    }

    fn database(mode: &str) -> Value {
        json!({"sessionId": "s", "userInputId": "f1", "turnId": "1", "itemId": "t",
            "toolCallId": "call_ab31", "toolName": "request_user_input",
            "questions": [{"id": "db_choice", "header": "Database",
                "question": "Which database should the new service use?",
                "selection": {"mode": mode},
                "options": [{"label": "Postgres", "description": "Matches the other services."},
                    {"label": "SQLite", "description": "Zero-ops, single node only."}]}],
            "autoResolutionMs": 120_000})
    }

    fn reply(answers: &[&str]) -> String {
        encode(&QuestionReply::Answers {
            answers: vec![answers.iter().map(ToString::to_string).collect()],
        })
        .unwrap()
    }

    #[test]
    fn answers_are_sent_as_labels_or_free_text() {
        let mut asks = Asks::default();
        let single = only(asks.said(QUESTION, &database("single")));
        assert!(
            asks.said("userInput/requested", &database("single"))
                .is_empty()
        );
        assert_eq!(single.harness_ref, "f1");
        assert_eq!(single.spec.kind, DecisionKind::Question);
        let sent = |choice: &str, request: &Value| {
            let (method, params) = decision(choice, request).unwrap();
            assert_eq!(method, "userInput/answer");
            params["answers"][0].clone()
        };
        assert_eq!(
            sent(&reply(&["Postgres"]), &single.request),
            json!({"questionId": "db_choice", "selectedLabel": "Postgres"})
        );
        assert_eq!(sent("SQLite", &single.request)["selectedLabel"], "SQLite");
        assert_eq!(
            sent(&reply(&["Whatever is cheapest"]), &single.request),
            json!({"questionId": "db_choice", "freeText": "Whatever is cheapest"})
        );
        let several = question("f1", &database("multiple"));
        assert_eq!(several.request["questions"][0]["multiple"], true);
        assert_eq!(
            sent(&reply(&["Postgres", "SQLite"]), &several.request),
            json!({"questionId": "db_choice", "selectedLabels": ["Postgres", "SQLite"]})
        );
        assert!(decision(&reply(&["Postgres", "SQLite"]), &single.request).is_err());
        assert!(decision(&reply(&[&"x".repeat(501)]), &single.request).is_err());
    }

    #[test]
    fn skip_cancels_and_a_settled_question_closes() {
        let mut asks = Asks::default();
        let asked = only(asks.said(QUESTION, &database("single")));
        let skip = encode(&QuestionReply::Skip).unwrap();
        let (method, params) = decision(&skip, &asked.request).unwrap();
        assert_eq!(method, "userInput/cancel");
        assert_eq!(params["userInputId"], "f1");
        let settled = json!({"sessionId": "s", "userInputId": "f1", "outcome": "timedOut"});
        assert!(matches!(
            asks.said("userInput/settled", &settled).as_slice(),
            [DriverEvent::DecisionClosed { harness_ref }] if harness_ref == "f1"
        ));
    }
}

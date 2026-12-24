//! "Allow for this chat": the permission rules a request suggests, granted
//! for the running session.
//!
//! A `can_use_tool` request can carry `permission_suggestions`, what the
//! CLI's own "don't ask again" would change. They come mixed. A real request
//! for `mkdir sub` suggested an allow rule for the project's settings file, a
//! folder to add and a switch to `acceptEdits`. Only the allow rules are
//! taken, and only for the session: a mode or a folder is a wider grant than
//! the choice says, RMA would go on showing the old mode, and a rule saved to
//! a file would outlive the chat.

use openremote_harness::AnswerOutcome;
use serde_json::{Value, json};

/// The choice's id on the wire, the word other Apps use for the same grant.
pub const CHOICE: &str = "always";
pub const LABEL: &str = "Allow for this chat";

/// The allow rules a request suggests, holding the wire's two rule fields and
/// nothing else. Empty when it suggests none.
fn rules(request: &Value) -> Vec<Value> {
    let list = |value: Option<&Value>| value.and_then(Value::as_array).cloned().unwrap_or_default();
    let word = |value: &Value, key: &str| value.get(key).and_then(Value::as_str).map(String::from);
    let mut rules = Vec::new();
    // A question is answered in the user's own words, which can be this
    // choice's word too.
    if word(request, "tool_name").as_deref() == Some("AskUserQuestion") {
        return rules;
    }
    for suggestion in list(request.get("permission_suggestions")) {
        if word(&suggestion, "type").as_deref() != Some("addRules")
            || word(&suggestion, "behavior").as_deref() != Some("allow")
        {
            continue;
        }
        for rule in list(suggestion.get("rules")) {
            let Some(tool) = word(&rule, "toolName").filter(|tool| !tool.is_empty()) else {
                continue;
            };
            let kept = match rule.get("ruleContent") {
                None | Some(Value::Null) => json!({"toolName": tool}),
                Some(Value::String(content)) if !content.is_empty() => {
                    json!({"toolName": tool, "ruleContent": content})
                }
                // A limit this build cannot read must not become a rule
                // without one, which allows the whole tool.
                Some(_) => continue,
            };
            if !rules.contains(&kept) {
                rules.push(kept);
            }
        }
    }
    rules
}

/// Whether the request suggests something the chat-wide choice can grant.
pub fn offered(request: &Value) -> bool {
    !rules(request).is_empty()
}

/// The `updatedPermissions` a chosen answer sends back. `None` for every
/// other choice, and for a request with no rule to grant: that answer allows
/// the one call and nothing more.
pub fn updated_permissions(choice: &str, request: &Value) -> Option<Value> {
    let rules = (choice == CHOICE).then(|| rules(request))?;
    (!rules.is_empty()).then(|| {
        json!([{
            "type": "addRules",
            "rules": rules,
            "behavior": "allow",
            "destination": "session"
        }])
    })
}

/// What an answer means for the chat. The grant is named as Claude Code
/// writes the rule, `Bash(mkdir sub *)`, because the tool's name alone would
/// claim more than was allowed.
pub fn answer_outcome(choice: &str, request: &Value) -> AnswerOutcome {
    if choice != CHOICE {
        return AnswerOutcome::default();
    }
    let granted = rules(request)
        .iter()
        .filter_map(|rule| {
            let tool = rule.get("toolName")?.as_str()?;
            Some(match rule.get("ruleContent").and_then(Value::as_str) {
                Some(content) => format!("{tool}({content})"),
                None => tool.to_string(),
            })
        })
        .collect::<Vec<_>>()
        .join(", ");
    AnswerOutcome {
        interrupts_turn: false,
        session_grant: (!granted.is_empty()).then_some(granted),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn suggesting(suggestions: Value) -> Value {
        json!({"tool_name": "Bash", "input": {}, "permission_suggestions": suggestions})
    }

    #[test]
    fn only_allow_rules_are_granted_and_only_for_the_session() {
        let request = suggesting(json!([
            {"type": "addRules", "behavior": "allow", "destination": "localSettings", "rules": [
                {"toolName": "Bash", "ruleContent": "mkdir sub *", "extra": true},
                {"toolName": "Read"}
            ]},
            {"type": "addRules", "behavior": "deny", "destination": "session",
             "rules": [{"toolName": "Write"}]},
            {"type": "replaceRules", "behavior": "allow", "destination": "session",
             "rules": [{"toolName": "Edit"}]},
            {"type": "addDirectories", "directories": ["/work"], "destination": "session"},
            {"type": "setMode", "mode": "acceptEdits", "destination": "session"}
        ]));
        assert!(offered(&request));
        assert_eq!(
            updated_permissions(CHOICE, &request),
            Some(json!([{
                "type": "addRules",
                "rules": [{"toolName": "Bash", "ruleContent": "mkdir sub *"}, {"toolName": "Read"}],
                "behavior": "allow",
                "destination": "session"
            }]))
        );
        assert_eq!(
            answer_outcome(CHOICE, &request),
            AnswerOutcome {
                interrupts_turn: false,
                session_grant: Some("Bash(mkdir sub *), Read".into()),
            }
        );
        for once in ["allow", "deny"] {
            assert_eq!(updated_permissions(once, &request), None);
            assert_eq!(answer_outcome(once, &request), AnswerOutcome::default());
        }
    }

    #[test]
    fn a_questions_own_answer_is_never_a_grant() {
        // The word is the user's answer here, not the chat-wide choice.
        let mut question = suggesting(json!([
            {"type": "addRules", "behavior": "allow", "rules": [{"toolName": "AskUserQuestion"}]}
        ]));
        question["tool_name"] = json!("AskUserQuestion");
        assert!(!offered(&question));
        assert_eq!(answer_outcome(CHOICE, &question), AnswerOutcome::default());
    }

    #[test]
    fn a_request_without_an_allow_rule_grants_nothing() {
        for request in [
            json!({"tool_name": "Bash", "input": {}}),
            suggesting(json!(null)),
            suggesting(json!("addRules")),
            // An edit suggests only a mode change.
            suggesting(json!([
                {"type": "setMode", "mode": "acceptEdits", "destination": "session"}
            ])),
            suggesting(json!([{"type": "addRules", "behavior": "allow", "rules": [
                {"toolName": ""}, {"ruleContent": "ls"}, "Bash",
                {"toolName": "Bash", "ruleContent": {"prefix": "ls"}},
                {"toolName": "Bash", "ruleContent": ""}
            ]}])),
        ] {
            assert!(!offered(&request), "{request}");
            assert_eq!(updated_permissions(CHOICE, &request), None, "{request}");
            assert_eq!(answer_outcome(CHOICE, &request), AnswerOutcome::default());
        }
    }
}

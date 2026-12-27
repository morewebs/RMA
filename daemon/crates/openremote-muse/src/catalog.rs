//! Muse's own models and skills.

use std::path::Path;

use openremote_harness::{
    AccountLaunch, CommandCatalog, CommandDescriptor, DriverError, ModelDescriptor, Resolution,
};
use serde_json::{Value, json};

use crate::rpc::{Connection, Open, command_id};

/// Every effort Muse has, for a model that does not say which it takes.
const EFFORTS: [&str; 8] = [
    "none", "minimal", "low", "medium", "high", "xhigh", "max", "ultra",
];

/// A skill the person can run by name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Skill {
    /// The word that names it to Muse, without the slash.
    pub selector: String,
    pub description: Option<String>,
    pub argument_hint: Option<String>,
    pub aliases: Vec<String>,
}

impl Skill {
    pub(crate) fn answers_to(&self, name: &str) -> bool {
        self.selector == name || self.aliases.iter().any(|alias| alias == name)
    }
}

pub(crate) async fn skills(
    connection: &Connection,
    session: &str,
) -> Result<Vec<Skill>, DriverError> {
    let answer = connection
        .call("skill/list", json!({"sessionId": session}))
        .await?;
    Ok(skills_from(&answer))
}

fn skills_from(answer: &Value) -> Vec<Skill> {
    let words = |value: &Value| {
        value
            .as_str()
            .filter(|words| !words.trim().is_empty())
            .map(String::from)
    };
    answer["skills"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            Some(Skill {
                selector: words(&row["selector"])?,
                description: words(&row["description"]),
                argument_hint: words(&row["argumentHint"]),
                aliases: row["aliases"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(words)
                    .collect(),
            })
        })
        .collect()
}

/// The skills a chat in `cwd` can run. Muse lists them for a session only,
/// so this opens one that leaves nothing behind.
pub async fn commands(resolution: &Resolution, cwd: &Path) -> Result<CommandCatalog, DriverError> {
    let open = Open {
        cwd: cwd.to_path_buf(),
        args: vec!["--no-session-log".into(), "--trust-workspace".into()],
        brief: true,
        ..Open::default()
    };
    let (connection, _incoming) = Connection::open(resolution, open).await?;
    let listed = async {
        let params = json!({
            "commandId": command_id(),
            "workspaceRoot": crate::driver::workspace(cwd),
        });
        let started = connection.call("session/start", params).await?;
        let session = started
            .pointer("/session/sessionId")
            .and_then(Value::as_str)
            .ok_or_else(|| DriverError::Protocol("Muse Code opened no session".into()))?;
        skills(&connection, session).await
    }
    .await;
    let _ = connection.close().await;
    Ok(CommandCatalog {
        commands: listed?
            .into_iter()
            .map(|skill| CommandDescriptor {
                name: skill.selector,
                description: skill.description,
                argument_hint: skill.argument_hint,
                aliases: skill.aliases,
            })
            .collect(),
        agents: Vec::new(),
    })
}

/// The models Muse offers, as an added account has them when one is given.
pub async fn models_on(
    resolution: &Resolution,
    account: Option<&AccountLaunch>,
) -> Result<Vec<ModelDescriptor>, DriverError> {
    let (connection, _incoming) = Connection::open(resolution, Open::question(account)).await?;
    let answer = connection.call("model/list", json!({})).await;
    let _ = connection.close().await;
    Ok(models_from(&answer?))
}

fn models_from(answer: &Value) -> Vec<ModelDescriptor> {
    answer["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let model = row["modelId"].as_str()?;
            let label = row["displayLabel"].as_str().filter(|label| *label != model);
            let efforts = match row["variants"].as_array() {
                Some(own) => own
                    .iter()
                    .filter_map(|effort| effort.as_str().map(String::from))
                    .collect(),
                None => EFFORTS.map(String::from).to_vec(),
            };
            Some(ModelDescriptor {
                model: model.to_string(),
                display_name: label.map(String::from),
                resolved_model: None,
                reasoning_efforts: efforts,
                is_default: row["isDefault"] == true,
                detail: None,
                note: None,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn models_come_with_their_own_efforts() {
        let models = models_from(&json!({"providerId": "meta", "models": [
            {"modelId": "muse-spark-1.2", "displayLabel": "Muse Spark 1.2", "isDefault": true,
             "variants": ["low", "high"]},
            {"modelId": "muse-flash", "displayLabel": "muse-flash", "isDefault": false,
             "variants": []},
            {"modelId": "muse-new", "displayLabel": "Muse New", "variants": {"kind": "unknown"}},
            {"displayLabel": "nothing to pick"},
        ]}));
        assert_eq!(models.len(), 3);
        assert_eq!(models[0].display_name.as_deref(), Some("Muse Spark 1.2"));
        assert_eq!(models[0].reasoning_efforts, ["low", "high"]);
        assert!(models[0].is_default);
        assert_eq!(models[1].display_name, None);
        assert!(models[1].reasoning_efforts.is_empty());
        assert_eq!(models[2].reasoning_efforts, EFFORTS);
    }

    #[test]
    fn a_skill_answers_to_its_selector_and_aliases() {
        let skills = skills_from(&json!({"skills": [
            {"selector": "acme:deploy", "displayName": "deploy", "description": "Ship it",
             "argumentHint": "<env>", "aliases": ["ship"], "source": "plugin"},
            {"selector": "", "displayName": "broken"},
        ]}));
        assert_eq!(skills.len(), 1);
        assert!(skills[0].answers_to("ship") && skills[0].answers_to("acme:deploy"));
        assert!(!skills[0].answers_to("deploy"));
        assert_eq!(skills[0].argument_hint.as_deref(), Some("<env>"));
    }
}

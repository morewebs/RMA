//! Structured replies ride the existing string answer/event so older
//! clients can still send a plain choice. New question requests advertise
//! the format before a console uses it.

use crate::DriverError;
use openremote_core::model::QuestionReply;
use serde::Deserialize;

const PREFIX: &str = "\0or-question/1:";

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(untagged)]
pub enum Response {
    Answers { answers: Vec<Vec<String>> },
    Skip { skip: bool },
    Text { text: String },
}

/// Keep the driver/plugin interface stable while the daemon and console
/// exchange typed replies. This is transport only, not the durable reply.
pub fn encode(reply: &QuestionReply) -> Result<String, DriverError> {
    let value = match reply {
        QuestionReply::Answers { answers } => serde_json::json!({ "answers": answers }),
        QuestionReply::Skip => serde_json::json!({ "skip": true }),
        QuestionReply::Text { text } => serde_json::json!({ "text": text }),
    };
    let encoded = format!("{PREFIX}{value}");
    decode(&encoded)?;
    Ok(encoded)
}

pub fn decode(choice: &str) -> Result<Option<Response>, DriverError> {
    let Some(encoded) = choice.strip_prefix(PREFIX) else {
        return Ok(None);
    };
    match serde_json::from_str(encoded) {
        Ok(Response::Answers { answers })
            if !answers.is_empty()
                && answers.iter().all(|group| {
                    !group.is_empty() && group.iter().all(|label| !label.trim().is_empty())
                }) =>
        {
            Ok(Some(Response::Answers { answers }))
        }
        Ok(Response::Skip { skip: true }) => Ok(Some(Response::Skip { skip: true })),
        Ok(Response::Text { text }) if !text.trim().is_empty() => Ok(Some(Response::Text { text })),
        _ => Err(invalid()),
    }
}

pub fn invalid() -> DriverError {
    DriverError::Protocol("The answer doesn’t match the App’s question.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v1_does_not_split_labels_or_confuse_skip_with_a_choice() {
        assert_eq!(decode("skip").unwrap(), None);
        assert_eq!(
            decode("\0or-question/1:{\"answers\":[[\"Paris, France\",\"Skip\"]]}").unwrap(),
            Some(Response::Answers {
                answers: vec![vec!["Paris, France".into(), "Skip".into()]]
            })
        );
        assert!(decode("\0or-question/1:{\"answers\":[[]]}").is_err());
        assert!(decode("\0or-question/1:{\"skip\":false}").is_err());
    }
}

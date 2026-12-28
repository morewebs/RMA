//! What a server says about its models, in the shapes the common ones use.

use openremote_core::{ConnectionModel, ModelType};
use serde_json::Value;

/// The models in a listing: `{data: [...]}`, `{models: [...]}` or a bare
/// array. None when the body is no listing at all.
pub(crate) fn read(body: &[u8]) -> Option<Vec<ConnectionModel>> {
    let value: Value = serde_json::from_slice(body).ok()?;
    let items = value["data"]
        .as_array()
        .or_else(|| value["models"].as_array())
        .or_else(|| value.as_array())?;
    let mut models: Vec<ConnectionModel> = Vec::new();
    for item in items {
        let id = ["id", "model", "name"]
            .into_iter()
            .find_map(|field| item[field].as_str())
            .or_else(|| item.as_str())
            .map(str::trim);
        let Some(id) = id.filter(|id| openremote_core::validate_model_id(id).is_ok()) else {
            continue;
        };
        if models.iter().any(|known| known.id == id) {
            continue;
        }
        let Some(model_type) = model_type(id, item) else {
            continue;
        };
        let name = ["display_name", "displayName", "name"]
            .into_iter()
            .find_map(|field| item[field].as_str())
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .unwrap_or(id);
        models.push(ConnectionModel {
            id: id.to_string(),
            name: name.to_string(),
            model_type,
            context: context(item),
            tools: tools(item),
            images: images(item),
            reasoning_efforts: Vec::new(),
            tested: false,
        });
    }
    Some(models)
}

/// A model the server did not list.
pub(crate) fn unlisted(id: &str) -> ConnectionModel {
    ConnectionModel {
        id: id.to_string(),
        name: id.to_string(),
        model_type: ModelType::Chat,
        context: None,
        tools: None,
        images: None,
        reasoning_efforts: Vec::new(),
        tested: false,
    }
}

/// None for a model no App or plugin can use, such as one for embeddings.
fn model_type(id: &str, item: &Value) -> Option<ModelType> {
    let lower = id.to_ascii_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    let has = |names: &[&str]| words.iter().any(|word| names.contains(word));
    if item["type"]
        .as_str()
        .is_some_and(|kind| kind.starts_with("embedding"))
        || has(&[
            "embed",
            "embedding",
            "embeddings",
            "rerank",
            "reranker",
            "moderation",
        ])
        || lower.contains("dall-e")
        || lower.contains("gpt-image")
    {
        return None;
    }
    let gives = |kind: &str| {
        let modes = item["architecture"]["output_modalities"].as_array();
        modes.is_some_and(|modes| modes.len() == 1 && modes[0] == kind)
    };
    if words.iter().any(|word| word.starts_with("whisper"))
        || has(&["transcribe", "transcription", "asr", "stt", "parakeet"])
    {
        return Some(ModelType::SpeechToText);
    }
    if has(&["tts", "kokoro", "orpheus", "piper"]) || gives("audio") || gives("speech") {
        return Some(ModelType::TextToSpeech);
    }
    Some(ModelType::Chat)
}

/// Only a size the server states for running the model. A trained size that it
/// may not be running with is not used.
fn context(item: &Value) -> Option<u64> {
    [
        "context_length",
        "max_model_len",
        "context_window",
        "max_input_tokens",
        "max_context_length",
    ]
    .into_iter()
    .find_map(|field| item[field].as_u64())
    .or_else(|| item["meta"]["n_ctx"].as_u64())
    .filter(|size| *size > 0)
}

fn tools(item: &Value) -> Option<bool> {
    item["capabilities"]["function_calling"]
        .as_bool()
        .or_else(|| {
            let known = item["supported_parameters"].as_array()?;
            Some(known.iter().any(|name| name == "tools"))
        })
}

fn images(item: &Value) -> Option<bool> {
    item["capabilities"]["vision"].as_bool().or_else(|| {
        let modes = item["architecture"]["input_modalities"].as_array()?;
        Some(modes.iter().any(|mode| mode == "image"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn listed(value: Value) -> Vec<ConnectionModel> {
        read(value.to_string().as_bytes()).unwrap()
    }

    #[test]
    fn every_common_shape_is_read_and_anything_else_is_not_a_listing() {
        for value in [
            json!({"object": "list", "data": [{"id": "a"}, {"id": "a"}, {"id": ""}]}),
            json!({"models": [{"name": "a"}]}),
            json!([{"model": "a"}]),
            json!(["a"]),
        ] {
            let models = listed(value.clone());
            assert_eq!(models.len(), 1, "{value}");
            assert_eq!(models[0].id, "a");
        }
        assert_eq!(listed(json!({"data": []})), []);
        assert!(read(b"<html></html>").is_none());
        assert!(read(br#"{"error":"Unexpected endpoint"}"#).is_none());
    }

    #[test]
    fn a_model_gets_its_type_and_only_the_facts_the_server_gave() {
        let models = listed(json!({"data": [
            {"id": "qwen3-coder", "max_model_len": 32768},
            {"id": "whisper-1"},
            {"id": "gpt-4o-mini-transcribe"},
            {"id": "hexgrad/Kokoro-82M"},
            {"id": "text-embedding-3-small"},
            {"id": "bge-reranker"},
            {"id": "llama3.2:3b", "meta": {"n_ctx_train": 131072}},
            {"id": "vendor/x", "name": "X", "context_length": 200000,
             "supported_parameters": ["tools"],
             "architecture": {"input_modalities": ["text", "image"], "output_modalities": ["text"]}},
        ]}));
        let types: Vec<_> = models
            .iter()
            .map(|m| (m.id.as_str(), m.model_type))
            .collect();
        assert_eq!(
            types,
            [
                ("qwen3-coder", ModelType::Chat),
                ("whisper-1", ModelType::SpeechToText),
                ("gpt-4o-mini-transcribe", ModelType::SpeechToText),
                ("hexgrad/Kokoro-82M", ModelType::TextToSpeech),
                ("llama3.2:3b", ModelType::Chat),
                ("vendor/x", ModelType::Chat),
            ]
        );
        assert_eq!(models[0].context, Some(32768));
        assert_eq!((models[0].tools, models[0].images), (None, None));
        assert_eq!(models[4].context, None);
        assert_eq!(models[5].name, "X");
        assert_eq!(
            (models[5].tools, models[5].images),
            (Some(true), Some(true))
        );
    }
}

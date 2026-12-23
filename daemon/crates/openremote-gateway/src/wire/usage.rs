use serde_json::{Value, json};

/// OpenAI counts cache reads and writes inside the input, Anthropic reports
/// them apart from it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Tokens {
    input: u64,
    output: u64,
    read: Option<u64>,
    written: Option<u64>,
    reasoning: u64,
}

impl Tokens {
    /// Reads Chat Completions or Responses usage. `None` when there is none,
    /// which is not the same as zero.
    pub fn parse(usage: &Value) -> Option<Self> {
        let count = |a: &str, b: &str| usage[a].as_u64().or_else(|| usage[b].as_u64());
        let input = count("input_tokens", "prompt_tokens")?;
        let details = match &usage["input_tokens_details"] {
            Value::Null => &usage["prompt_tokens_details"],
            details => details,
        };
        let read = details["cached_tokens"].as_u64().filter(|n| *n <= input);
        let written = details["cache_write_tokens"]
            .as_u64()
            .filter(|n| *n <= input - read.unwrap_or(0));
        let reasoning = usage["output_tokens_details"]["reasoning_tokens"]
            .as_u64()
            .or_else(|| usage["completion_tokens_details"]["reasoning_tokens"].as_u64());
        Some(Self {
            input,
            output: count("output_tokens", "completion_tokens").unwrap_or(0),
            read,
            written,
            reasoning: reasoning.unwrap_or(0),
        })
    }

    pub fn messages(self) -> Value {
        let mut value = json!({
            "input_tokens": self.input - self.read.unwrap_or(0) - self.written.unwrap_or(0),
            "output_tokens": self.output,
        });
        if let Some(n) = self.read {
            value["cache_read_input_tokens"] = json!(n);
        }
        if let Some(n) = self.written {
            value["cache_creation_input_tokens"] = json!(n);
        }
        value
    }

    pub fn responses(self) -> Value {
        json!({
            "input_tokens": self.input,
            "input_tokens_details": {"cached_tokens": self.read.unwrap_or(0)},
            "output_tokens": self.output,
            "output_tokens_details": {"reasoning_tokens": self.reasoning},
            "total_tokens": self.input.saturating_add(self.output),
        })
    }
}

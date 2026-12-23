//! Reads an Anthropic Messages request into steps both OpenAI formats can be
//! written from.

use serde_json::Value;

use super::{Part, ToolKind, ToolNames, WireError, is_set};

#[derive(Debug, PartialEq)]
pub(super) enum Step {
    System(String),
    User(Vec<Part>),
    Assistant(String),
    Call {
        id: String,
        name: String,
        arguments: String,
    },
    Result {
        id: String,
        parts: Vec<Part>,
    },
}

pub(super) struct Tool<'a> {
    pub name: String,
    pub description: &'a str,
    pub schema: &'a Value,
}

pub(super) enum Choice {
    Auto,
    None,
    Required,
    Tool(String),
}

pub(super) struct Request<'a> {
    pub steps: Vec<Step>,
    pub tools: Vec<Tool<'a>>,
    pub choice: Option<Choice>,
    pub one_call_at_a_time: bool,
    pub effort: Option<&'static str>,
    pub schema: Option<&'a Value>,
    pub max_tokens: Option<u64>,
    pub names: ToolNames,
}

pub(super) fn read(body: &Value) -> Result<Request<'_>, WireError> {
    if is_set(&body["mcp_servers"]) {
        return Err(WireError::tool("mcp_servers", "mcp_toolset"));
    }
    let mut names = ToolNames::default();
    let mut tools = Vec::new();
    for tool in body["tools"].as_array().into_iter().flatten() {
        let name = tool["name"].as_str().unwrap_or("unnamed");
        let schema = &tool["input_schema"];
        if !schema.is_object() {
            return Err(WireError::tool(
                name,
                tool["type"].as_str().unwrap_or("unknown"),
            ));
        }
        tools.push(Tool {
            name: names.add(None, name, ToolKind::Function),
            description: tool["description"].as_str().unwrap_or_default(),
            schema,
        });
    }

    let mut steps = Vec::new();
    if let Some(text) = system_text(&body["system"]) {
        steps.push(Step::System(text));
    }
    let messages = body["messages"]
        .as_array()
        .filter(|messages| !messages.is_empty())
        .ok_or_else(|| WireError::invalid("The request has no messages."))?;
    for message in messages {
        match message["role"].as_str() {
            Some("system") => {
                steps.extend(system_text(&message["content"]).map(Step::System));
            }
            Some("user") => user(&mut steps, &message["content"])?,
            Some("assistant") => assistant(&mut steps, &message["content"], &mut names)?,
            _ => return Err(WireError::invalid("A message has an unknown role.")),
        }
    }
    if !steps.iter().any(|step| !matches!(step, Step::System(_))) {
        return Err(WireError::invalid("The request has no message text."));
    }

    let choice = &body["tool_choice"];
    let output = &body["output_config"];
    Ok(Request {
        steps,
        choice: match choice["type"].as_str() {
            None => None,
            Some("auto") => Some(Choice::Auto),
            Some("none") => Some(Choice::None),
            Some("any") => Some(Choice::Required),
            Some("tool") => {
                let name = required(choice, "name")?;
                Some(Choice::Tool(names.add(None, name, ToolKind::Function)))
            }
            Some(_) => return Err(WireError::invalid("The tool choice is not supported.")),
        },
        one_call_at_a_time: choice["disable_parallel_tool_use"] == true,
        // The levels above high are not offered by every OpenAI-style model, and
        // one that lacks them refuses the whole request.
        effort: match output["effort"].as_str() {
            Some("low") => Some("low"),
            Some("medium") => Some("medium"),
            Some("high" | "xhigh" | "max") => Some("high"),
            _ => None,
        },
        schema: [
            &output["format"]["schema"],
            &body["output_format"]["schema"],
        ]
        .into_iter()
        .find(|schema| schema.is_object()),
        max_tokens: body["max_tokens"].as_u64(),
        tools,
        names,
    })
}

fn required<'a>(value: &'a Value, field: &str) -> Result<&'a str, WireError> {
    value[field]
        .as_str()
        .ok_or_else(|| WireError::invalid(format!("A message part is missing its {field}.")))
}

fn system_text(content: &Value) -> Option<String> {
    let text = match content {
        Value::String(text) => text.clone(),
        content => content
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|block| block["text"].as_str())
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n"),
    };
    (!text.is_empty()).then_some(text)
}

fn blocks(content: &Value) -> Result<&[Value], WireError> {
    content
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| WireError::invalid("A message has no readable content."))
}

fn user(steps: &mut Vec<Step>, content: &Value) -> Result<(), WireError> {
    if let Some(text) = content.as_str() {
        steps.push(Step::User(vec![Part::Text(text.to_owned())]));
        return Ok(());
    }
    let mut parts = Vec::new();
    for block in blocks(content)? {
        if block["type"] == "tool_result" {
            if !parts.is_empty() {
                steps.push(Step::User(std::mem::take(&mut parts)));
            }
            steps.push(Step::Result {
                id: required(block, "tool_use_id")?.to_owned(),
                parts: tool_result(block)?,
            });
        } else {
            parts.extend(part(block)?);
        }
    }
    if !parts.is_empty() {
        steps.push(Step::User(parts));
    }
    Ok(())
}

fn assistant(
    steps: &mut Vec<Step>,
    content: &Value,
    names: &mut ToolNames,
) -> Result<(), WireError> {
    if let Some(text) = content.as_str() {
        steps.push(Step::Assistant(text.to_owned()));
        return Ok(());
    }
    for block in blocks(content)? {
        match block["type"].as_str() {
            Some("tool_use") => steps.push(Step::Call {
                id: required(block, "id")?.to_owned(),
                name: names.add(None, required(block, "name")?, ToolKind::Function),
                arguments: match &block["input"] {
                    Value::Null => "{}".to_owned(),
                    input => input.to_string(),
                },
            }),
            // Only the model that wrote its thinking can read it back.
            Some("thinking" | "redacted_thinking") => {}
            _ => {
                if let Some(Part::Text(text)) = part(block)? {
                    steps.push(Step::Assistant(text));
                }
            }
        }
    }
    Ok(())
}

fn tool_result(block: &Value) -> Result<Vec<Part>, WireError> {
    let mut parts = Vec::new();
    if block["is_error"] == true {
        parts.push(Part::Text("The tool returned an error:".to_owned()));
    }
    match &block["content"] {
        Value::Null => {}
        Value::String(text) => parts.push(Part::Text(text.clone())),
        content => {
            for block in blocks(content)? {
                parts.extend(part(block)?);
            }
        }
    }
    Ok(parts)
}

fn part(block: &Value) -> Result<Option<Part>, WireError> {
    Ok(Some(match block["type"].as_str() {
        Some("text") => match required(block, "text")? {
            "" => return Ok(None),
            text => Part::Text(text.to_owned()),
        },
        Some("image") => image(&block["source"])?,
        Some("document") => document(block)?,
        Some("tool_reference") => Part::Text(required(block, "tool_name")?.to_owned()),
        // A call or result in the wrong place would break their pairing.
        Some("tool_use" | "tool_result") | None => {
            return Err(WireError::invalid("A message part is in the wrong place."));
        }
        Some(kind) => Part::note(&format!("a {kind} block")),
    }))
}

fn image(source: &Value) -> Result<Part, WireError> {
    Ok(match source["type"].as_str() {
        Some("base64") => Part::Image(format!(
            "data:{};base64,{}",
            required(source, "media_type")?,
            required(source, "data")?
        )),
        Some("url") => Part::Image(required(source, "url")?.to_owned()),
        _ => Part::note("an image stored on Anthropic's servers"),
    })
}

fn document(block: &Value) -> Result<Part, WireError> {
    let source = &block["source"];
    let title = block["title"].as_str().filter(|title| !title.is_empty());
    let text = match (source["type"].as_str(), source["media_type"].as_str()) {
        (Some("base64"), Some("application/pdf")) => {
            let data = required(source, "data")?;
            return Ok(Part::pdf(
                title,
                format!("data:application/pdf;base64,{data}"),
            ));
        }
        (Some("text"), _) => required(source, "data")?.to_owned(),
        (Some("content"), _) => system_text(&source["content"]).unwrap_or_default(),
        _ => return Ok(Part::note("a document it cannot read")),
    };
    Ok(Part::Text(match title {
        Some(title) => format!("{title}\n{text}"),
        None => text,
    }))
}

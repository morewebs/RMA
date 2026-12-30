use serde_json::{Value, json};

use super::*;

fn limits() -> ModelLimits {
    ModelLimits::named("m")
}

fn data(value: Value) -> SseEvent {
    SseEvent::data(value.to_string())
}

/// Runs a translator to the end of the connection.
fn run(stream: &mut dyn Translator, events: Vec<SseEvent>) -> Vec<SseEvent> {
    let mut out = Vec::new();
    for event in events {
        out.extend(stream.push(event));
    }
    out.extend(stream.finish());
    out
}

fn kinds(events: &[SseEvent]) -> Vec<String> {
    events.iter().filter_map(|e| e.event.clone()).collect()
}

fn last(events: &[SseEvent]) -> Value {
    events.last().and_then(SseEvent::json).unwrap()
}

fn delta(delta: Value) -> SseEvent {
    data(json!({"choices":[{"index":0,"delta":delta,"finish_reason":null}]}))
}

fn stop(reason: &str) -> SseEvent {
    data(json!({"choices":[{"index":0,"delta":{},"finish_reason":reason}]}))
}

fn done() -> SseEvent {
    SseEvent::data("[DONE]")
}

fn call(index: u64, id: &str, name: &str, arguments: &str) -> SseEvent {
    delta(
        json!({"tool_calls":[{"index":index,"id":id,"type":"function",
        "function":{"name":name,"arguments":arguments}}]}),
    )
}

fn more(index: u64, arguments: &str) -> SseEvent {
    delta(json!({"tool_calls":[{"index":index,"function":{"arguments":arguments}}]}))
}

fn chat_usage() -> SseEvent {
    data(
        json!({"choices":[],"usage":{"prompt_tokens":100,"completion_tokens":20,"total_tokens":120,
        "prompt_tokens_details":{"cached_tokens":40},
        "completion_tokens_details":{"reasoning_tokens":5}}}),
    )
}

/// Two parallel calls whose arguments arrive interleaved.
fn two_calls() -> Vec<SseEvent> {
    vec![
        delta(json!({"role":"assistant","content":"On it."})),
        call(0, "call_a", "Read", ""),
        more(0, "{\"path\":"),
        call(1, "call_b", "Grep", "{\"q\""),
        more(0, "\"a.rs\"}"),
        more(1, ":\"x\"}"),
        stop("tool_calls"),
        chat_usage(),
        done(),
    ]
}

fn to_messages(events: Vec<SseEvent>) -> Vec<SseEvent> {
    run(&mut messages_to_chat::Stream::new(Reply::default()), events)
}

fn to_responses(events: Vec<SseEvent>) -> Vec<SseEvent> {
    run(
        &mut responses_to_chat::Stream::new(Reply::default()),
        events,
    )
}

fn from_responses(events: Vec<Value>) -> Vec<SseEvent> {
    let events = events.iter().map(SseEvent::typed).collect();
    run(
        &mut messages_to_responses::Stream::new(Reply::default()),
        events,
    )
}

fn asks(messages: Value) -> Value {
    json!({"model":"claude","max_tokens":1000,"stream":true,"messages":messages})
}

fn conversation() -> Value {
    asks(json!([
        {"role":"user","content":"look"},
        {"role":"assistant","content":[
            {"type":"thinking","thinking":"secret thought","signature":"s"},
            {"type":"text","text":"Reading."},
            {"type":"tool_use","id":"t1","name":"Read","input":{"p":1}},
            {"type":"tool_use","id":"t2","name":"Shot","input":{}}]},
        {"role":"user","content":[
            {"type":"tool_result","tool_use_id":"t1","content":"nope","is_error":true},
            {"type":"tool_result","tool_use_id":"t2","content":[
                {"type":"text","text":"screen"},
                {"type":"image","source":{"type":"base64","media_type":"image/png","data":"QUJD"}}]},
            {"type":"text","text":"go on"}]}
    ]))
}

// Server-sent events

#[test]
fn events_survive_any_split_and_both_line_endings() {
    let body = "event: a\r\ndata: {\"t\":\"\u{e9}\"}\r\n\r\n: comment\n\ndata: one\ndata: two\n\n";
    for size in 1..body.len() {
        let mut decoder = SseDecoder::default();
        let mut events = Vec::new();
        for chunk in body.as_bytes().chunks(size) {
            events.extend(decoder.push(chunk).unwrap());
        }
        assert_eq!(events.len(), 2, "{size}");
        assert_eq!(events[0].json().unwrap()["type"], "a");
        assert_eq!(events[0].json().unwrap()["t"], "\u{e9}");
        assert_eq!(events[1].data, "one\ntwo");
        assert_eq!(decoder.finish(), None);
    }
}

#[test]
fn a_last_event_without_its_blank_line_counts_only_when_whole() {
    let last = |body: &[u8]| {
        let mut decoder = SseDecoder::default();
        assert!(decoder.push(body).unwrap().is_empty());
        decoder.finish()
    };
    assert!(last(b"data: [DONE]").unwrap().is_done());
    assert!(last(b"data: [DONE]\n").unwrap().is_done());
    assert!(last(b"data: {\"a\":").is_none());
}

#[test]
fn an_encoded_event_reads_back() {
    let event = SseEvent {
        event: Some("x".into()),
        data: "a\nb".into(),
    };
    let read = SseDecoder::default().push(event.encode().as_bytes());
    assert_eq!(read.unwrap(), [event]);
}

// Messages to Chat Completions

#[test]
fn chat_gets_system_text_tool_results_and_their_images() {
    let mut body = conversation();
    body["system"] = json!([{"type":"text","text":"rules"},{"type":"text","text":"more"}]);
    let out = messages_to_chat::request(body, &limits()).unwrap().body;
    assert_eq!(
        out["messages"],
        json!([
            {"role":"system","content":"rules\n\nmore"},
            {"role":"user","content":"look"},
            {"role":"assistant","content":"Reading.","tool_calls":[
                {"id":"t1","type":"function","function":{"name":"Read","arguments":"{\"p\":1}"}},
                {"id":"t2","type":"function","function":{"name":"Shot","arguments":"{}"}}]},
            {"role":"tool","tool_call_id":"t1","content":"The tool returned an error:\nnope"},
            {"role":"tool","tool_call_id":"t2","content":"screen\n[The image is in the next message]"},
            {"role":"user","content":[
                {"type":"text","text":"Image from the tool result:"},
                {"type":"image_url","image_url":{"url":"data:image/png;base64,QUJD"}},
                {"type":"text","text":"go on"}]}
        ])
    );
    assert_eq!(out["model"], "m");
    assert_eq!(out["stream"], true);
    assert_eq!(out["stream_options"]["include_usage"], true);
    assert_eq!(out["max_tokens"], 1000);
}

#[test]
fn thinking_never_reaches_another_model() {
    for body in [
        messages_to_chat::request(conversation(), &limits()),
        messages_to_responses::request(conversation(), &limits()),
    ] {
        assert!(!body.unwrap().body.to_string().contains("secret thought"));
    }
}

#[test]
fn chat_gets_a_late_system_message_as_a_reminder() {
    let body = asks(json!([
        {"role":"user","content":"a"},
        {"role":"system","content":"be brief"},
        {"role":"system","content":[]}
    ]));
    let out = messages_to_chat::request(body, &limits()).unwrap().body;
    assert_eq!(
        out["messages"],
        json!([{"role":"user",
            "content":"a\n\n<system-reminder>\nbe brief\n</system-reminder>"}])
    );
}

#[test]
fn chat_answers_a_call_that_was_interrupted() {
    let body = asks(json!([
        {"role":"assistant","content":[{"type":"tool_use","id":"t","name":"Read","input":{}}]},
        {"role":"user","content":"never mind"}
    ]));
    let out = messages_to_chat::request(body, &limits()).unwrap().body;
    assert_eq!(out["messages"][1]["tool_call_id"], "t");
    assert_eq!(out["messages"][2]["content"], "never mind");
}

#[test]
fn a_model_without_images_gets_a_note_instead() {
    let model = ModelLimits {
        images: Some(false),
        ..limits()
    };
    for out in [
        messages_to_chat::request(conversation(), &model),
        messages_to_responses::request(conversation(), &model),
    ] {
        let text = out.unwrap().body.to_string();
        assert!(text.contains("cannot read images"), "{text}");
        assert!(!text.contains("QUJD"));
    }
}

#[test]
fn chat_takes_tools_choices_and_formats() {
    let mut body = asks(json!([{"role":"user","content":"a"}]));
    body["tools"] = json!([{"name":"Read","description":"d","input_schema":{"type":"object"},
        "defer_loading":true}]);
    body["tool_choice"] = json!({"type":"tool","name":"Read","disable_parallel_tool_use":true});
    body["output_config"] =
        json!({"effort":"max","format":{"type":"json_schema","schema":{"a":1}}});
    body["stop_sequences"] = json!(["X"]);
    let out = messages_to_chat::request(body.clone(), &limits())
        .unwrap()
        .body;
    assert_eq!(
        out["tools"],
        json!([{"type":"function","function":
            {"name":"Read","description":"d","parameters":{"type":"object"}}}])
    );
    assert_eq!(out["tool_choice"]["function"]["name"], "Read");
    assert_eq!(out["parallel_tool_calls"], false);
    assert_eq!(out["response_format"]["json_schema"]["schema"]["a"], 1);
    assert_eq!(out["stop"], json!(["X"]));
    assert!(out.get("reasoning_effort").is_none());

    let model = ModelLimits {
        reasoning: Some(true),
        ..limits()
    };
    let out = messages_to_chat::request(body, &model).unwrap().body;
    assert_eq!(out["reasoning_effort"], "high");
}

#[test]
fn a_ceiling_is_fitted_to_the_model_or_left_out() {
    let ask = |max: u64, model: ModelLimits| {
        let mut body = asks(json!([{"role":"user","content":"a"}]));
        body["max_tokens"] = json!(max);
        messages_to_chat::request(body, &model).unwrap().body["max_tokens"].clone()
    };
    assert_eq!(ask(64_000, limits()), Value::Null);
    let small = ModelLimits {
        context: Some(8000),
        ..limits()
    };
    let fitted = ask(64_000, small).as_u64().unwrap();
    assert!((1024..8000).contains(&fitted), "{fitted}");
    let capped = ModelLimits {
        max_output: Some(4096),
        ..limits()
    };
    assert_eq!(ask(64_000, capped), 4096);
}

#[test]
fn a_server_tool_is_refused_by_name() {
    let mut body = asks(json!([{"role":"user","content":"a"}]));
    body["tools"] = json!([{"type":"web_search_20250305","name":"web_search"}]);
    for error in [
        messages_to_chat::request(body.clone(), &limits()).unwrap_err(),
        messages_to_responses::request(body, &limits()).unwrap_err(),
    ] {
        assert_eq!(error.status, 400);
        assert!(error.message.contains("\"web_search\""), "{error}");
        // The wording Claude Code looks for.
        assert!(error.message.contains("Input tag 'web_search_20250305'"));
    }
}

#[test]
fn messages_gets_text_and_two_whole_calls() {
    let out = to_messages(two_calls());
    assert_eq!(
        kinds(&out),
        [
            "message_start",
            "content_block_start",
            "content_block_delta",
            "content_block_stop",
            "content_block_start",
            "content_block_delta",
            "content_block_stop",
            "content_block_start",
            "content_block_delta",
            "content_block_stop",
            "message_delta",
            "message_stop"
        ]
    );
    let whole = collect::messages(&out).unwrap();
    assert_eq!(
        whole["content"],
        json!([
            {"type":"text","text":"On it."},
            {"type":"tool_use","id":"call_a","name":"Read","input":{"path":"a.rs"}},
            {"type":"tool_use","id":"call_b","name":"Grep","input":{"q":"x"}}
        ])
    );
    assert_eq!(whole["stop_reason"], "tool_use");
    assert_eq!(
        whole["usage"],
        json!({"input_tokens":60,"cache_read_input_tokens":40,"output_tokens":20})
    );
}

#[test]
fn text_is_passed_on_as_it_arrives() {
    let mut stream = messages_to_chat::Stream::new(Reply::default());
    let out = stream.push(delta(json!({"content":"Hel"})));
    assert_eq!(last(&out)["delta"]["text"], "Hel");
}

#[test]
fn chat_stop_reasons_become_messages_ones() {
    for (from, to) in [
        ("stop", "end_turn"),
        ("length", "max_tokens"),
        ("content_filter", "refusal"),
    ] {
        let out = to_messages(vec![delta(json!({"content":"a"})), stop(from), done()]);
        assert_eq!(collect::messages(&out).unwrap()["stop_reason"], to);
    }
}

#[test]
fn a_stream_cut_mid_call_is_an_error_and_never_a_call() {
    // Every place the connection can break before the turn is over.
    for cut in 1..6 {
        let events: Vec<_> = two_calls().into_iter().take(cut).collect();
        let out = to_messages(events.clone());
        assert_eq!(last(&out)["type"], "error", "{cut}");
        assert!(!out.iter().any(|e| e.data.contains("tool_use")), "{cut}");
        assert_eq!(collect::messages(&out).unwrap_err().0, 502);

        let out = to_responses(events);
        assert_eq!(last(&out)["type"], "response.failed", "{cut}");
        assert!(
            !out.iter().any(|e| e.data.contains("function_call")),
            "{cut}"
        );
    }
}

#[test]
fn a_call_cut_by_the_length_limit_is_left_out() {
    let events = vec![
        call(0, "call_a", "Read", "{}"),
        call(1, "call_b", "Write", "{\"text\":\"half"),
        stop("length"),
        done(),
    ];
    let whole = collect::messages(&to_messages(events)).unwrap();
    assert_eq!(whole["stop_reason"], "max_tokens");
    assert_eq!(whole["content"].as_array().unwrap().len(), 1);
    assert_eq!(whole["content"][0]["name"], "Read");
}

#[test]
fn a_call_stopped_by_a_filter_before_its_arguments_is_left_out() {
    let events = vec![call(0, "a", "Write", ""), stop("content_filter"), done()];
    let whole = collect::messages(&to_messages(events)).unwrap();
    assert_eq!(whole["stop_reason"], "refusal");
    assert_eq!(whole["content"], json!([]));
}

#[test]
fn broken_arguments_are_an_error_even_when_the_server_says_done() {
    let events = vec![call(0, "a", "Read", "{\"p\":"), stop("tool_calls"), done()];
    assert_eq!(last(&to_messages(events))["type"], "error");
}

#[test]
fn calls_all_numbered_zero_stay_apart() {
    let events = vec![
        call(0, "call_a", "Read", "{\"n\":1}"),
        call(0, "call_b", "Read", "{\"n\":2}"),
        stop("stop"),
        done(),
    ];
    let whole = collect::messages(&to_messages(events)).unwrap();
    assert_eq!(whole["content"][0]["input"]["n"], 1);
    assert_eq!(whole["content"][1]["input"]["n"], 2);
    assert_eq!(whole["stop_reason"], "tool_use");
}

#[test]
fn a_call_without_a_usable_id_gets_one() {
    let events = vec![
        call(0, "", "Read", ""),
        call(1, "functions.Read:1", "Read", "{}"),
        stop("tool_calls"),
        done(),
    ];
    let whole = collect::messages(&to_messages(events)).unwrap();
    let id = |at: usize| whole["content"][at]["id"].as_str().unwrap().to_owned();
    assert!(id(0).starts_with("call_") && id(1).starts_with("call_"));
    assert_ne!(id(0), id(1));
    assert_eq!(whole["content"][0]["input"], json!({}));
}

#[test]
fn an_error_inside_a_chat_stream_reaches_the_app() {
    let error = data(json!({"error":{"message":"Out of memory","code":503}}));
    let out = to_messages(vec![delta(json!({"content":"a"})), error.clone(), done()]);
    assert_eq!(last(&out)["error"]["message"], "Out of memory");
    assert_eq!(last(&out)["error"]["type"], "overloaded_error");
    let out = to_responses(vec![error]);
    assert_eq!(last(&out)["response"]["error"]["message"], "Out of memory");
    let out = to_messages(vec![SseEvent::data("<html>")]);
    assert_eq!(last(&out)["type"], "error");
}

#[test]
fn a_server_that_ignores_streaming_still_works() {
    let body = json!({"choices":[{"message":{"role":"assistant","content":"hi"},
        "finish_reason":"stop"}],"usage":{"prompt_tokens":1,"completion_tokens":2}});
    let out = messages_to_chat::Stream::new(Reply::default()).whole(body.clone());
    assert_eq!(collect::messages(&out).unwrap()["content"][0]["text"], "hi");
    let out = responses_to_chat::Stream::new(Reply::default()).whole(body);
    let whole = collect::responses(&out).unwrap();
    assert_eq!(whole["output"][0]["content"][0]["text"], "hi");
    assert_eq!(whole["usage"]["total_tokens"], 3);
}

// Tool names

#[test]
fn long_tool_names_come_back_whole() {
    let long = format!("mcp__server__{}", "x".repeat(80));
    let twin = format!("{long}y");
    let mut body = asks(json!([
        {"role":"assistant","content":[{"type":"tool_use","id":"t","name":long,"input":{}}]},
        {"role":"user","content":[{"type":"tool_result","tool_use_id":"t"}]}
    ]));
    body["tools"] = json!([{"name":long,"input_schema":{}},{"name":twin,"input_schema":{}}]);

    let chat = messages_to_chat::request(body.clone(), &limits()).unwrap();
    let sent = |at: usize| {
        let name = chat.body["tools"][at]["function"]["name"].as_str();
        name.unwrap().to_owned()
    };
    assert!(sent(0).len() <= 64 && sent(1).len() <= 64);
    assert_ne!(sent(0), sent(1));
    assert_eq!(
        chat.body["messages"][0]["tool_calls"][0]["function"]["name"],
        sent(0)
    );
    let events = vec![call(0, "a", &sent(1), "{}"), stop("tool_calls"), done()];
    let out = run(&mut messages_to_chat::Stream::new(chat.reply), events);
    assert_eq!(
        collect::messages(&out).unwrap()["content"][0]["name"],
        twin.as_str()
    );

    let native = messages_to_responses::request(body, &limits()).unwrap();
    let sent = native.body["tools"][0]["name"].as_str().unwrap().to_owned();
    assert!(sent.len() <= 64);
    let item = json!({"type":"function_call","call_id":"c","name":sent,"arguments":"{}"});
    let events = [
        json!({"type":"response.output_item.done","output_index":0,"item":item}),
        json!({"type":"response.completed","response":{"output":[item]}}),
    ];
    let out = run(
        &mut messages_to_responses::Stream::new(native.reply),
        events.iter().map(SseEvent::typed).collect(),
    );
    assert_eq!(
        collect::messages(&out).unwrap()["content"][0]["name"],
        long.as_str()
    );

    let codex = json!({"model":"g","input":"a","tools":[
        {"type":"function","name":long,"parameters":{}}]});
    let codex = responses_to_chat::request(codex, &limits()).unwrap();
    let sent = codex.body["tools"][0]["function"]["name"].as_str().unwrap();
    assert!(sent.len() <= 64);
    let events = vec![call(0, "a", sent, "{}"), stop("tool_calls"), done()];
    let out = run(&mut responses_to_chat::Stream::new(codex.reply), events);
    assert_eq!(
        collect::responses(&out).unwrap()["output"][0]["name"],
        long.as_str()
    );
}

// Messages to Responses

#[test]
fn responses_gets_instructions_calls_and_image_results() {
    let mut body = conversation();
    body["system"] = json!("rules");
    body["output_config"] = json!({"effort":"xhigh"});
    body["tools"] = json!([{"name":"Read","input_schema":{"type":"object"}}]);
    body["tool_choice"] = json!({"type":"any"});
    let out = messages_to_responses::request(body, &limits())
        .unwrap()
        .body;
    assert_eq!(out["instructions"], "rules");
    assert_eq!(out["reasoning"]["effort"], "high");
    assert_eq!(out["tool_choice"], "required");
    assert_eq!(out["tools"][0]["strict"], false);
    assert_eq!(out["max_output_tokens"], 1000);
    assert_eq!(out["store"], false);
    assert_eq!(
        out["input"],
        json!([
            {"role":"user","content":[{"type":"input_text","text":"look"}]},
            {"role":"assistant","content":"Reading."},
            {"type":"function_call","call_id":"t1","name":"Read","arguments":"{\"p\":1}"},
            {"type":"function_call","call_id":"t2","name":"Shot","arguments":"{}"},
            {"type":"function_call_output","call_id":"t1",
                "output":"The tool returned an error:\nnope"},
            {"type":"function_call_output","call_id":"t2","output":[
                {"type":"input_text","text":"screen"},
                {"type":"input_image","image_url":"data:image/png;base64,QUJD"}]},
            {"role":"user","content":[{"type":"input_text","text":"go on"}]}
        ])
    );
}

#[test]
fn stop_sequences_are_refused_where_there_are_none() {
    let mut body = asks(json!([{"role":"user","content":"a"}]));
    body["stop_sequences"] = json!(["X"]);
    assert!(messages_to_responses::request(body, &limits()).is_err());
}

fn responses_calls() -> Vec<Value> {
    let item = |id: &str, name: &str, arguments: &str| {
        json!({"type":"function_call","call_id":id,"name":name,"arguments":arguments,
            "namespace":"client","status":"completed"})
    };
    let (a, b) = (
        item("call_a", "Read", "{\"p\":1}"),
        item("call_b", "Grep", "{\"q\":2}"),
    );
    vec![
        json!({"type":"response.created","response":{}}),
        json!({"type":"response.output_item.done","output_index":0,
            "item":{"type":"reasoning","summary":[{"type":"summary_text","text":"hidden thought"}]}}),
        json!({"type":"response.output_text.delta","output_index":1,"delta":"On "}),
        json!({"type":"response.output_text.delta","output_index":1,"delta":"it."}),
        json!({"type":"response.output_item.done","output_index":1,
            "item":{"type":"message","content":[{"type":"output_text","text":"On it."}]}}),
        json!({"type":"response.function_call_arguments.delta","output_index":2,"delta":"{\"p\""}),
        json!({"type":"response.function_call_arguments.delta","output_index":3,"delta":"{\"q\""}),
        json!({"type":"response.output_item.done","output_index":2,"item":a}),
        json!({"type":"response.output_item.done","output_index":3,"item":b}),
        json!({"type":"response.completed","response":{"output":[],
            "usage":{"input_tokens":100,"output_tokens":9,
                "input_tokens_details":{"cached_tokens":30}}}}),
    ]
}

#[test]
fn a_responses_stream_becomes_a_message() {
    let out = from_responses(responses_calls());
    assert!(!out.iter().any(|e| e.data.contains("hidden thought")));
    let whole = collect::messages(&out).unwrap();
    assert_eq!(
        whole["content"],
        json!([
            {"type":"text","text":"On it."},
            {"type":"tool_use","id":"call_a","name":"Read","input":{"p":1}},
            {"type":"tool_use","id":"call_b","name":"Grep","input":{"q":2}}
        ])
    );
    assert_eq!(whole["stop_reason"], "tool_use");
    assert_eq!(whole["usage"]["input_tokens"], 70);
}

#[test]
fn text_listed_again_at_the_end_is_not_repeated() {
    let item = json!({"type":"message","content":[{"type":"output_text","text":"hi"}]});
    let out = from_responses(vec![
        json!({"type":"response.output_text.delta","delta":"hi"}),
        json!({"type":"response.completed","response":{"output":[
            {"type":"reasoning","summary":[]}, item]}}),
    ]);
    assert_eq!(
        collect::messages(&out).unwrap()["content"],
        json!([{"type":"text","text":"hi"}])
    );
    let out = from_responses(vec![
        json!({"type":"response.completed","response":{"output":[item]}}),
    ]);
    assert_eq!(collect::messages(&out).unwrap()["content"][0]["text"], "hi");
}

#[test]
fn a_responses_stream_cut_mid_call_is_an_error() {
    let out = from_responses(responses_calls().into_iter().take(7).collect());
    assert_eq!(last(&out)["type"], "error");
    assert!(!out.iter().any(|e| e.data.contains("tool_use")));
}

#[test]
fn an_incomplete_response_drops_its_half_call() {
    let half = json!({"type":"function_call","call_id":"c","name":"Write",
        "arguments":"{\"text\":\"ha","status":"incomplete"});
    let out = from_responses(vec![
        json!({"type":"response.output_item.done","output_index":0,"item":half}),
        json!({"type":"response.incomplete","response":{"output":[half],
            "incomplete_details":{"reason":"max_output_tokens"}}}),
    ]);
    let whole = collect::messages(&out).unwrap();
    assert_eq!(whole["content"], json!([]));
    assert_eq!(whole["stop_reason"], "max_tokens");
}

#[test]
fn a_plan_limit_inside_a_stream_uses_our_words() {
    let failed = json!({"type":"response.failed","response":{"error":{
        "code":"subscription_sharing_usage_limit_exceeded","message":"x"}}});
    let out = from_responses(vec![failed.clone()]);
    assert_eq!(last(&out)["error"]["message"], PLAN_LIMIT_MESSAGE);
    assert_eq!(last(&out)["error"]["type"], "rate_limit_error");
    let out = run(&mut plan::Stream::new(), vec![SseEvent::typed(&failed)]);
    assert_eq!(
        last(&out)["response"]["error"]["code"],
        "subscription_sharing_usage_limit_exceeded"
    );
}

// Responses to Chat Completions

fn codex() -> Value {
    json!({
        "model":"g","stream":true,"instructions":"base",
        "tools":[
            {"type":"function","name":"shell","description":"run","parameters":{"type":"object"}},
            {"type":"custom","name":"apply_patch","description":"edit",
                "format":{"type":"grammar","syntax":"lark","definition":"start: x"}},
            {"type":"namespace","name":"mcp","tools":[
                {"type":"function","name":"find","parameters":{"type":"object"}}]}
        ],
        "tool_choice":"auto","parallel_tool_calls":true,
        "input":[
            {"type":"message","role":"developer","content":[{"type":"input_text","text":"perms"}]},
            {"type":"message","role":"user","content":[{"type":"input_text","text":"go"},
                {"type":"input_image","image_url":"data:image/png;base64,QQ"}]},
            {"type":"reasoning","encrypted_content":"zzz","summary":[]},
            {"type":"function_call","call_id":"a","name":"find","namespace":"mcp","arguments":"{}"},
            {"type":"custom_tool_call","call_id":"b","name":"apply_patch","input":"*** x"},
            {"type":"custom_tool_call_output","call_id":"b","output":"ok"},
            {"type":"function_call_output","call_id":"a","output":[
                {"type":"input_text","text":"found"},
                {"type":"input_image","image_url":"data:image/png;base64,Qg"}]}
        ]
    })
}

#[test]
fn codex_history_becomes_a_chat() {
    let out = responses_to_chat::request(codex(), &limits()).unwrap().body;
    assert_eq!(
        out["messages"],
        json!([
            {"role":"system","content":"base\n\nperms"},
            {"role":"user","content":[{"type":"text","text":"go"},
                {"type":"image_url","image_url":{"url":"data:image/png;base64,QQ"}}]},
            {"role":"assistant","content":null,"tool_calls":[
                {"id":"a","type":"function","function":{"name":"mcp__find","arguments":"{}"}},
                {"id":"b","type":"function","function":
                    {"name":"apply_patch","arguments":"{\"input\":\"*** x\"}"}}]},
            {"role":"tool","tool_call_id":"b","content":"ok"},
            {"role":"tool","tool_call_id":"a","content":"found\n[The image is in the next message]"},
            {"role":"user","content":[{"type":"text","text":"Image from the tool result:"},
                {"type":"image_url","image_url":{"url":"data:image/png;base64,Qg"}}]}
        ])
    );
    let custom = &out["tools"][1]["function"];
    assert_eq!(custom["parameters"]["required"], json!(["input"]));
    assert!(custom["description"].as_str().unwrap().contains("start: x"));
    assert_eq!(out["tools"][2]["function"]["name"], "mcp__find");
}

#[test]
fn a_chat_stream_becomes_a_codex_response() {
    let reply = responses_to_chat::request(codex(), &limits())
        .unwrap()
        .reply;
    let events = vec![
        delta(json!({"content":"On it."})),
        call(0, "a", "mcp__find", "{\"q\""),
        more(0, ":1}"),
        call(1, "b", "apply_patch", "{\"input\":\"*** y\"}"),
        stop("tool_calls"),
        chat_usage(),
        done(),
    ];
    let out = run(&mut responses_to_chat::Stream::new(reply), events);
    let numbers: Vec<_> = out
        .iter()
        .map(|e| e.json().unwrap()["sequence_number"].as_u64().unwrap())
        .collect();
    assert_eq!(numbers, (0..out.len() as u64).collect::<Vec<_>>());
    assert_eq!(kinds(&out)[0], "response.created");
    assert!(kinds(&out).contains(&"response.custom_tool_call_input.done".to_owned()));

    let whole = collect::responses(&out).unwrap();
    assert_eq!(whole["status"], "completed");
    assert_eq!(whole["model"], "g");
    assert_eq!(whole["output"][0]["content"][0]["text"], "On it.");
    let find = &whole["output"][1];
    assert_eq!(find["type"], "function_call");
    assert_eq!(
        (&find["name"], &find["namespace"]),
        (&json!("find"), &json!("mcp"))
    );
    assert_eq!(find["arguments"], "{\"q\":1}");
    let patch = &whole["output"][2];
    assert_eq!(patch["type"], "custom_tool_call");
    assert_eq!(patch["input"], "*** y");
    assert_eq!(whole["usage"]["input_tokens"], 100);
    assert_eq!(whole["usage"]["input_tokens_details"]["cached_tokens"], 40);
    assert_eq!(
        whole["usage"]["output_tokens_details"]["reasoning_tokens"],
        5
    );
}

#[test]
fn a_length_limit_is_an_incomplete_response() {
    let out = to_responses(vec![delta(json!({"content":"a"})), stop("length"), done()]);
    let whole = collect::responses(&out).unwrap();
    assert_eq!(whole["status"], "incomplete");
    assert_eq!(whole["incomplete_details"]["reason"], "max_output_tokens");
}

#[test]
fn codex_tools_only_openai_runs_are_refused_by_name() {
    let mut body = codex();
    body["tools"] = json!([{"type":"web_search"}]);
    let error = responses_to_chat::request(body, &limits()).unwrap_err();
    assert!(error.message.contains("\"web_search\""), "{error}");
}

#[test]
fn a_conversation_kept_elsewhere_is_refused() {
    let mut body = codex();
    body["previous_response_id"] = json!("resp_1");
    assert!(responses_to_chat::request(body.clone(), &limits()).is_err());
    assert!(plan::prepare(body).is_err());
}

// ChatGPT plan

#[test]
fn a_plan_request_keeps_to_the_preview_limits() {
    let mut body = codex();
    for field in [
        "max_output_tokens",
        "temperature",
        "metadata",
        "user",
        "service_tier",
    ] {
        body[field] = json!(1);
    }
    body["stream"] = json!(false);
    body["input"][0]["role"] = json!("system");
    let prepared = plan::prepare(body).unwrap();
    assert!(!prepared.reply.wants_stream);
    let out = prepared.body;
    for field in [
        "max_output_tokens",
        "temperature",
        "metadata",
        "user",
        "service_tier",
    ] {
        assert!(out.get(field).is_none(), "{field}");
    }
    assert_eq!(
        (&out["store"], &out["stream"]),
        (&json!(false), &json!(true))
    );
    assert_eq!(out["input"][0]["role"], "developer");
    let tools = out["tools"].as_array().unwrap();
    assert!(tools.iter().all(|tool| tool["type"] == "namespace"));
    assert_eq!(tools[0]["name"], "client");
    assert_eq!(tools[0]["tools"][1]["name"], "apply_patch");
    assert_eq!(tools[1]["name"], "mcp");
    assert_eq!(out["input"][3]["namespace"], "mcp");
    assert_eq!(out["input"][4]["namespace"], "client");
}

#[test]
fn fast_mode_reaches_a_plan_and_no_other_tier_does() {
    let mut body = codex();
    body["service_tier"] = json!("priority");
    let out = plan::prepare(body.clone()).unwrap().body;
    assert_eq!(out["service_tier"], "priority");
    body["service_tier"] = json!("flex");
    let out = plan::prepare(body).unwrap().body;
    assert!(out.get("service_tier").is_none());
}

#[test]
fn a_chosen_tool_is_the_only_one_a_plan_is_offered() {
    let mut body = codex();
    body["tool_choice"] = json!({"type":"function","name":"shell"});
    let out = plan::prepare(body.clone()).unwrap().body;
    assert_eq!(out["tool_choice"], "required");
    assert_eq!(out["tools"].as_array().unwrap().len(), 1);
    assert_eq!(out["tools"][0]["tools"][0]["name"], "shell");

    body["tool_choice"] = json!({"type":"function","name":"find","namespace":"mcp"});
    let out = plan::prepare(body.clone()).unwrap().body;
    assert_eq!(out["tools"][0]["name"], "mcp");

    body["tool_choice"] = json!({"type":"function","name":"gone"});
    assert!(plan::prepare(body).is_err());
}

#[test]
fn tools_a_plan_cannot_run_are_refused_by_name() {
    for kind in ["tool_search", "image_generation", "code_interpreter", "mcp"] {
        let body = json!({"model":"g","input":"a","tools":[{"type":kind}]});
        let error = plan::prepare(body).unwrap_err();
        assert!(error.message.contains(kind), "{error}");
    }
}

#[test]
fn plan_events_come_back_with_the_apps_own_tool_names() {
    let ours = json!({"type":"function_call","name":"shell","namespace":"client"});
    let theirs = json!({"type":"function_call","name":"find","namespace":"mcp"});
    let events = [
        json!({"type":"response.output_item.done","item":ours}),
        json!({"type":"response.completed","response":{"output":[ours, theirs]}}),
    ];
    let out = run(
        &mut plan::Stream::new(),
        events.iter().map(SseEvent::typed).collect(),
    );
    assert_eq!(out.len(), 2);
    assert!(out[0].json().unwrap()["item"].get("namespace").is_none());
    let output = &last(&out)["response"]["output"];
    assert!(output[0].get("namespace").is_none());
    assert_eq!(output[1]["namespace"], "mcp");
}

#[test]
fn a_plan_stream_that_breaks_off_fails() {
    let created = SseEvent::typed(&json!({"type":"response.created","response":{}}));
    let out = run(&mut plan::Stream::new(), vec![created]);
    assert_eq!(last(&out)["type"], "response.failed");
}

#[test]
fn claude_code_on_a_plan() {
    let mut body = conversation();
    body["tools"] = json!([{"name":"Read","input_schema":{"type":"object"}}]);
    let translated = messages_to_responses::request(body, &limits()).unwrap();
    let out = plan::prepare(translated.body).unwrap().body;
    assert!(out.get("max_output_tokens").is_none());
    assert_eq!(out["tools"][0]["type"], "namespace");
    assert_eq!(out["input"][2]["namespace"], "client");
    let events = responses_calls().iter().map(SseEvent::typed).collect();
    let out = run(
        &mut messages_to_responses::Stream::new(translated.reply),
        events,
    );
    assert_eq!(
        collect::messages(&out).unwrap()["content"][1]["name"],
        "Read"
    );
}

// Messages between Codex's agents

/// A request from Codex after it used a subagent. `payload` is the text as
/// Codex filed it.
fn with_agents(payload: &str) -> Value {
    let spawn = json!({"type":"function","name":"spawn_agent","parameters":{"type":"object",
        "properties":{"message":{"type":"string","encrypted":true},
            "encrypted":{"type":"boolean","default":true}}}});
    let group = json!([{"type":"namespace","name":"collaboration","tools":[spawn]}]);
    json!({"model":"g","stream":true,"tools":group,"input":[
        {"type":"additional_tools","role":"developer","tools":group},
        {"type":"message","role":"user","content":[{"type":"input_text","text":"go"}]},
        {"type":"agent_message","id":"amsg_1","author":"/root","recipient":"/root/a","content":[
            {"type":"input_text","text":"Payload:\n"},
            {"type":"encrypted_content","encrypted_content":payload}]},
        {"type":"function_call","call_id":"a","name":"spawn_agent","namespace":"collaboration",
            "arguments":"{}"},
        {"type":"function_call_output","call_id":"a","output":"ok"}
    ]})
}

#[test]
fn a_plan_gets_messages_between_agents_as_ordinary_ones() {
    let out = plan::prepare(with_agents("Read the notes")).unwrap().body;
    assert_eq!(
        out["input"][2],
        json!({"type":"message","role":"user","content":[
            {"type":"input_text","text":"Payload:\n"},
            {"type":"input_text","text":"Read the notes"}]})
    );
    for tools in [&out["tools"], &out["input"][0]["tools"]] {
        // OpenAI refuses a changed schema under Codex's own name.
        assert_eq!(tools[0]["name"], "subagents");
        let fields = &tools[0]["tools"][0]["parameters"]["properties"];
        assert_eq!(fields["message"], json!({"type":"string"}));
        // The tool's own argument of that name stays.
        assert_eq!(
            fields["encrypted"],
            json!({"type":"boolean","default":true})
        );
    }
    assert_eq!(out["input"][3]["namespace"], "subagents");
}

#[test]
fn a_chosen_agent_tool_is_found_under_its_plan_name() {
    let mut body = with_agents("Read the notes");
    body["tool_choice"] =
        json!({"type":"function","name":"spawn_agent","namespace":"collaboration"});
    let out = plan::prepare(body).unwrap().body;
    assert_eq!(out["tool_choice"], "required");
    assert_eq!(out["tools"][0]["name"], "subagents");
}

#[test]
fn a_sealed_message_from_an_older_turn_does_not_stop_the_chat() {
    let out = plan::prepare(with_agents("gAAAAABrNKuy8M2pfpS5")).unwrap();
    let text = out.body["input"][2]["content"][1]["text"].as_str().unwrap();
    assert!(text.starts_with("[RMA could not pass on"), "{text}");
    assert!(!out.body.to_string().contains("gAAAA"));
}

#[test]
fn a_chat_server_gets_the_text_between_agents() {
    let out = responses_to_chat::request(with_agents("Read the notes"), &limits()).unwrap();
    let messages = out.body["messages"].to_string();
    assert!(messages.contains("Read the notes"), "{messages}");
    assert!(!messages.contains("could not pass on"), "{messages}");
}

#[test]
fn codex_is_told_that_a_call_is_not_sealed() {
    let call = json!({"type":"function_call","name":"spawn_agent","namespace":"subagents"});
    let done = json!({"type":"response.output_item.done","item":call});
    let out = run(&mut plan::Stream::new(), vec![SseEvent::typed(&done)]);
    let item = &out[0].json().unwrap()["item"];
    assert_eq!(item["encrypted_function_args"], json!([]));
    assert_eq!(item["namespace"], "collaboration");
}

// Errors

#[test]
fn refusals_are_read_in_every_shape() {
    for body in [
        json!({"error":{"message":"Bad thing","type":"x"}}),
        json!({"error":"Bad thing"}),
        json!({"detail":"Bad thing"}),
        json!({"object":"error","message":"Bad thing"}),
    ] {
        let body = body.to_string();
        let (status, out) = messages_to_chat::error(400, body.as_bytes());
        assert_eq!(status, 400);
        assert_eq!(
            out,
            json!({"type":"error","error":{"type":"invalid_request_error","message":"Bad thing"}})
        );
        let (_, out) = responses_to_chat::error(400, body.as_bytes());
        assert_eq!(out["error"]["message"], "Bad thing");
    }
    let (status, out) = messages_to_responses::error(502, b"<html>");
    assert_eq!(status, 502);
    assert_eq!(out["error"]["type"], "api_error");
}

#[test]
fn a_refusal_never_repeats_a_key() {
    let body = br#"{"error":{"message":"Incorrect key sk-abc123 or \"Bearer qwerty\" given"}}"#;
    for status in [400, 401, 403] {
        let text = UpstreamError::parse(status, body).message;
        assert!(
            !text.contains("abc123") && !text.contains("qwerty"),
            "{text}"
        );
    }
}

#[test]
fn a_full_context_is_said_in_words_claude_code_knows() {
    let body = br#"{"error":{"message":"This model's maximum context length is 8192 tokens"}}"#;
    let (_, out) = messages_to_chat::error(400, body);
    let text = out["error"]["message"].as_str().unwrap();
    assert!(text.starts_with("prompt is too long"), "{text}");
    let (_, out) = responses_to_chat::error(400, body);
    assert_eq!(out["error"]["code"], "context_length_exceeded");
}

// Probes

fn encode(events: &[SseEvent]) -> String {
    events.iter().map(SseEvent::encode).collect()
}

#[test]
fn probes_are_small_and_in_the_servers_own_format() {
    for (format, path) in [
        (Format::Messages, "messages"),
        (Format::Responses, "responses"),
        (Format::Chat, "chat/completions"),
    ] {
        let reply = probe::reply(format, "m");
        assert_eq!(reply.path, path);
        assert_eq!(reply.body["model"], "m");
        assert!(reply.body.get("tools").is_none());
        let tool = probe::tool(format, "m").body;
        assert!(tool["tools"][0].to_string().contains("rma_check"));
        assert!(tool.to_string().len() < 600);
    }
    let body = probe::tool(Format::Responses, "m").body;
    assert!(plan::prepare(body).is_ok());
}

#[test]
fn probe_answers_are_read_in_each_format() {
    let chat = vec![
        call(0, "a", "rma_check", "{\"word\":\"ready\"}"),
        stop("tool_calls"),
        done(),
    ];
    let messages = encode(&to_messages(chat.clone()));
    let responses = encode(&to_responses(chat.clone()));
    let chat = encode(&chat);
    for (format, body) in [
        (Format::Chat, &chat),
        (Format::Messages, &messages),
        (Format::Responses, &responses),
    ] {
        let answer = probe::read(format, 200, body.as_bytes()).unwrap();
        assert!(answer.replied() && answer.used_tool(), "{format:?}");
    }
    assert!(probe::read(Format::Messages, 200, chat.as_bytes()).is_err());
    assert!(probe::read(Format::Chat, 200, messages.as_bytes()).is_err());
    assert!(probe::read(Format::Chat, 200, b"{\"error\":\"no\"}").is_err());
    assert_eq!(probe::read(Format::Chat, 404, b"").unwrap_err().status, 404);
}

#[test]
fn malformed_message_events_are_an_error() {
    let start = json!({"type":"message_start","message":{"usage":"none"}});
    let end = json!({"type":"message_delta","delta":{"stop_reason":"end_turn"},
        "usage":{"output_tokens":1}});
    let stop = json!({"type":"message_stop"});
    let read = |events: &[&Value]| {
        let events: Vec<_> = events.iter().map(|e| SseEvent::typed(e)).collect();
        probe::read(Format::Messages, 200, encode(&events).as_bytes())
    };
    assert!(read(&[&json!({"type":"message_start","message":"x"}), &end, &stop]).is_err());
    assert!(read(&[&end, &stop]).is_err());
    assert!(
        read(&[
            &start,
            &json!({"type":"content_block_start","content_block":"x"}),
            &json!({"type":"content_block_delta","delta":{"text":"x"}}),
        ])
        .is_err()
    );
    assert!(read(&[&start, &end, &stop]).is_ok());
}

#[test]
fn a_probe_reply_without_a_call_says_so() {
    let body = json!({"content":[{"type":"text","text":"ready"}],"stop_reason":"end_turn"});
    let answer = probe::read(Format::Messages, 200, body.to_string().as_bytes()).unwrap();
    assert!(answer.replied() && !answer.used_tool());
}

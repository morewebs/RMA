use axum::routing::post;

use super::*;

const KEY: &str = "fixture-key-1";

struct Fixed(String);

impl Upstreams for Fixed {
    fn target(&self, access: &Access) -> Finding {
        let url = format!("{}/v1/{}", self.0, access.speaks.path());
        Box::pin(async move {
            Ok(Target {
                url,
                headers: vec![("authorization", format!("Bearer {KEY}"))],
            })
        })
    }
}

struct Off;

impl Upstreams for Off {
    fn target(&self, _: &Access) -> Finding {
        Box::pin(async { Err(failed(403, "'Office' is turned off in Models")) })
    }
}

fn access(speaks: Speaks) -> Access {
    Access {
        chat: "chat-1".into(),
        connection: "c-1".into(),
        app: "claude".into(),
        speaks,
        model: ModelLimits::named("coder"),
        others: vec![ModelLimits::named("other")],
    }
}

/// The headers and body of every request a fixture server was sent.
type Seen = Arc<Mutex<Vec<(HeaderMap, Value)>>>;

/// A server that answers every request the same way and keeps what it was sent.
async fn upstream(status: u16, kind: &'static str, body: String) -> (String, Seen) {
    let seen = Seen::default();
    let keep = Arc::clone(&seen);
    let router = Router::new().fallback(post(move |headers: HeaderMap, sent: String| {
        let (keep, body) = (Arc::clone(&keep), body.clone());
        async move {
            let sent = serde_json::from_str(&sent).unwrap();
            keep.lock().unwrap().push((headers, sent));
            let status = StatusCode::from_u16(status).unwrap();
            (status, [(header::CONTENT_TYPE, kind)], body)
        }
    }));
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (address, seen)
}

fn client() -> reqwest::Client {
    reqwest::Client::builder().no_proxy().build().unwrap()
}

fn hello(stream: bool) -> String {
    json!({
        "model": "claude-haiku-4-5",
        "max_tokens": 100,
        "stream": stream,
        "messages": [{"role": "user", "content": "hello"}],
    })
    .to_string()
}

fn chat_stream(chunks: &[Value], done: bool) -> String {
    let mut text: String = chunks
        .iter()
        .map(|chunk| format!("data: {chunk}\n\n"))
        .collect();
    if done {
        text.push_str("data: [DONE]\n\n");
    }
    text
}

#[tokio::test]
async fn everyone_without_a_live_token_gets_one_identical_answer() {
    let gateway = Gateway::start(Arc::new(Off)).unwrap();
    let grant = gateway.grant(access(Speaks::Chat));
    let bearer = format!("Bearer {}", grant.token());
    let url = format!("{}/v1/messages", grant.base_url);
    let cases: [(&str, Vec<(&str, &str)>); 6] = [
        ("no token", vec![]),
        ("wrong token", vec![("authorization", "Bearer rma-wrong")]),
        ("wrong x-api-key", vec![("x-api-key", "rma-wrong")]),
        (
            "a foreign host",
            vec![("authorization", &bearer), ("host", "evil.example")],
        ),
        (
            "a web page",
            vec![
                ("authorization", &bearer),
                ("origin", "https://evil.example"),
            ],
        ),
        (
            "a page with no origin of its own",
            vec![("authorization", &bearer), ("origin", "null")],
        ),
    ];
    let mut answers = Vec::new();
    for (name, headers) in cases {
        for url in [&url, &format!("{}/anything", grant.base_url)] {
            let mut request = client().post(url).body(hello(true));
            for (header, value) in &headers {
                request = request.header(*header, *value);
            }
            let response = request.send().await.unwrap();
            let status = response.status().as_u16();
            assert_eq!(status, 403, "{name}");
            answers.push((status, response.text().await.unwrap()));
        }
    }
    answers.dedup();
    assert_eq!(answers.len(), 1);

    // The token itself works, sent either way.
    for (header, value) in [
        ("authorization", bearer.as_str()),
        ("x-api-key", grant.token()),
    ] {
        let response = client()
            .get(format!("{}/v1/models", grant.base_url))
            .header(header, value)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
    }
}

#[tokio::test]
async fn a_token_dies_with_its_grant_and_no_other() {
    let gateway = Gateway::start(Arc::new(Off)).unwrap();
    let ended = gateway.grant(access(Speaks::Chat));
    let going_on = gateway.grant(access(Speaks::Chat));
    assert_ne!(ended.token(), going_on.token());
    assert!(!format!("{ended:?}").contains(ended.token()));
    let url = format!("{}/v1/models", ended.base_url);
    let token = ended.token().to_string();
    drop(ended);
    let status = |token: String| {
        let request = client().get(&url).bearer_auth(token);
        async move { request.send().await.unwrap().status().as_u16() }
    };
    assert_eq!(status(token).await, 403);
    assert_eq!(status(going_on.token().to_string()).await, 200);
}

#[tokio::test]
async fn a_messages_app_gets_its_answer_from_a_chat_completions_server() {
    let chunks = [
        json!({"choices":[{"index":0,"delta":{"role":"assistant","content":"Hel"}}]}),
        json!({"choices":[{"index":0,"delta":{"content":"lo"}}]}),
        json!({"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}),
    ];
    let (server, seen) = upstream(200, "text/event-stream", chat_stream(&chunks, true)).await;
    let gateway = Gateway::start(Arc::new(Fixed(server))).unwrap();
    let grant = gateway.grant(access(Speaks::Chat));
    let ask = |body: String| {
        client()
            .post(format!("{}/v1/messages?beta=true", grant.base_url))
            .bearer_auth(grant.token())
            .body(body)
            .send()
    };
    let streamed = ask(hello(true)).await.unwrap();
    assert_eq!(streamed.headers()["content-type"], "text/event-stream");
    let text = streamed.text().await.unwrap();
    assert!(text.contains("message_start") && text.contains("message_stop"));
    assert!(text.contains("Hel") && text.contains("lo"));

    let whole: Value =
        serde_json::from_str(&ask(hello(false)).await.unwrap().text().await.unwrap()).unwrap();
    assert_eq!(whole["content"][0]["text"], "Hello");
    assert_eq!(whole["stop_reason"], "end_turn");

    let mut named: Value = serde_json::from_str(&hello(true)).unwrap();
    named["model"] = json!("other");
    ask(named.to_string()).await.unwrap();

    let seen = seen.lock().unwrap();
    assert_eq!(seen[0].0["authorization"], format!("Bearer {KEY}"));
    assert!(!format!("{:?}", seen[0].0).contains(grant.token()));
    // A name the server does not have becomes the chat's model.
    assert_eq!(seen[0].1["model"], "coder");
    assert_eq!(seen[2].1["model"], "other");
}

#[tokio::test]
async fn an_answer_cut_off_inside_a_tool_call_ends_in_an_error() {
    let chunks = [json!({"choices":[{"index":0,"delta":{"tool_calls":[
        {"index":0,"id":"call_1","type":"function",
         "function":{"name":"edit","arguments":"{\"path\":\"a"}}
    ]}}]})];
    let (server, _) = upstream(200, "text/event-stream", chat_stream(&chunks, false)).await;
    let gateway = Gateway::start(Arc::new(Fixed(server))).unwrap();
    let grant = gateway.grant(access(Speaks::Chat));
    let mut body: Value = serde_json::from_str(&hello(true)).unwrap();
    body["tools"] = json!([{"name":"edit","input_schema":{"type":"object"}}]);
    let text = client()
        .post(format!("{}/v1/messages", grant.base_url))
        .bearer_auth(grant.token())
        .body(body.to_string())
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(text.contains("event: error"), "{text}");
    assert!(!text.contains("tool_use"), "{text}");
}

#[tokio::test]
async fn a_refusal_keeps_its_status_and_loses_the_key() {
    let said = json!({"error": {"message": format!("bad request from {KEY}")}}).to_string();
    let (server, _) = upstream(400, "application/json", said).await;
    let gateway = Gateway::start(Arc::new(Fixed(server))).unwrap();
    let grant = gateway.grant(access(Speaks::Chat));
    let response = client()
        .post(format!("{}/v1/messages", grant.base_url))
        .bearer_auth(grant.token())
        .body(hello(true))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 400);
    let text = response.text().await.unwrap();
    assert!(text.contains("[hidden]") && !text.contains(KEY), "{text}");
}

#[tokio::test]
async fn a_source_that_was_turned_off_says_so_in_the_apps_format() {
    let gateway = Gateway::start(Arc::new(Off)).unwrap();
    let grant = gateway.grant(access(Speaks::Chat));
    for (path, body) in [
        ("messages", hello(true)),
        (
            "responses",
            json!({"model":"coder","input":"hello","stream":true}).to_string(),
        ),
    ] {
        let response = client()
            .post(format!("{}/v1/{path}", grant.base_url))
            .bearer_auth(grant.token())
            .body(body)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 403, "{path}");
        let body: Value = serde_json::from_str(&response.text().await.unwrap()).unwrap();
        assert_eq!(body["error"]["message"], "'Office' is turned off in Models");
    }
}

#[tokio::test]
async fn a_token_count_needs_no_server() {
    let gateway = Gateway::start(Arc::new(Off)).unwrap();
    let grant = gateway.grant(access(Speaks::Plan));
    let response = client()
        .post(format!("{}/v1/messages/count_tokens", grant.base_url))
        .header("x-api-key", grant.token())
        .body(hello(false))
        .send()
        .await
        .unwrap();
    let body: Value = serde_json::from_str(&response.text().await.unwrap()).unwrap();
    assert!(body["input_tokens"].as_u64().unwrap() > 0);
}

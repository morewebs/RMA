use super::*;

/// docs/cloud-trust-model.md is the route-by-route table of what a peer
/// may ask: every row of `PEER_ROUTES` is on it, and its count matches.
#[test]
fn the_trust_model_page_lists_every_peer_route() {
    let page = include_str!("../../../../../docs/cloud-trust-model.md");
    let count = |tier: Tier| PEER_ROUTES.iter().filter(|(_, _, t)| *t == tier).count();
    let line = format!(
        "{} rows: {} Sync, {} Machine, {} Chat, {} Read, {} Machine MCP.",
        PEER_ROUTES.len(),
        count(Tier::Sync),
        count(Tier::Machine),
        count(Tier::Chat),
        count(Tier::Read),
        count(Tier::MachineMcp),
    );
    assert!(page.contains(&line), "the page should say: {line}");
    assert!(page.contains("## The five tiers"));
    for (method, path, _) in PEER_ROUTES {
        let row = format!("| `{method} {path}` |");
        assert!(
            page.contains(&row),
            "the page has no row for {method} {path}"
        );
    }
}

/// The browser's routes are this device's alone: its bookmarks, settings,
/// history and the import that reads other browsers' files here. A peer
/// reaches none of them (the `sync.browser` note is not a route).
#[test]
fn no_browser_route_is_open_to_another_device() {
    for (method, path, _) in PEER_ROUTES {
        assert!(
            !path.starts_with("/browser") && !path.contains("/browser/"),
            "{method} {path} is a peer route"
        );
    }
}

#[test]
fn snapshot_and_fork_routes_stay_chat_tier_only() {
    for (method, path, tier) in PEER_ROUTES {
        assert!(!path.starts_with("/api/chats"), "{method} {path}");
        if path.contains("/snapshots") || path.contains("/revert") || path.ends_with("/fork") {
            assert!(
                *tier == Tier::Chat,
                "{method} {path} must require Chat tier so private chats stay invisible"
            );
        }
    }
}

#[test]
fn local_only_routes_never_appear_in_peer_routes() {
    for (method, path, _) in PEER_ROUTES {
        assert!(
            *path != "/openapi.json"
                && *path != "/features"
                && !path.starts_with("/hub-probe")
                && !path.starts_with("/cloud")
                && !path.starts_with("/daemon")
                && !path.starts_with("/machine-setup")
                && !path.starts_with("/agent-context")
                && !path.starts_with("/sites")
                && !path.starts_with("/browser")
                && !path.ends_with("/accounts/{account}/key")
                && !path.contains("/plugins/tools")
                && !path.contains("/plugins/call")
                && !path.contains("/agents/tools")
                && !path.contains("/agents/call")
                && !path.contains("/bots/tools")
                && !path.contains("/bots/call")
                && !(*method == "POST" && path.contains("/added-context")),
            "{method} {path} must never be a peer route"
        );
    }
}

/// The switch, the link, the list and its undo are the owner's, on this
/// computer. Another device has the three routes the gateway calls and no
/// other, and those only behind the tier that checks who is calling.
#[test]
fn only_the_gateways_three_machine_mcp_routes_are_peer_routes() {
    let rows: Vec<_> = PEER_ROUTES
        .iter()
        .filter(|(_, path, tier)| path.contains("machine-mcp") || *tier == Tier::MachineMcp)
        .map(|(method, path, tier)| (*method, *path, *tier == Tier::MachineMcp))
        .collect();
    assert_eq!(
        rows,
        [
            ("POST", "/machine-mcp/describe", true),
            ("POST", "/machine-mcp/call", true),
            ("POST", "/machine-mcp/cancel", true),
        ]
    );
}

/// The user may allow an app from another device; no device may ask in an
/// app's name, or it could read back what that app may do.
#[test]
fn another_device_answers_apps_but_never_speaks_for_one() {
    let rows: Vec<_> = PEER_ROUTES
        .iter()
        .filter(|(_, path, _)| path.contains("mcp-apps"))
        .map(|(method, path, tier)| (*method, *path, *tier == Tier::Machine))
        .collect();
    assert_eq!(
        rows,
        [
            ("GET", "/mcp-apps", true),
            ("PUT", "/mcp-apps/{id}", true),
            ("DELETE", "/mcp-apps/{id}", true),
        ]
    );
}

#[tokio::test]
async fn console_mounts_bots_openapi_and_lifecycle_behind_bearer_auth_only() {
    use axum::body::to_bytes;
    use tower::ServiceExt;

    let dir = tempfile::TempDir::new().expect("tempdir");
    let token = "test-console-token".to_string();
    let store = Arc::new(std::sync::Mutex::new(
        openremote_core::Store::open(dir.path().to_path_buf()).expect("store"),
    ));
    let supervisor = crate::supervisor::Supervisor::new(
        Arc::clone(&store),
        crate::registry::HarnessRegistry::none(),
    );
    let app = App::assemble(
        crate::app::AppOptions {
            data_dir: dir.path().to_path_buf(),
            token: token.clone(),
            cloud: openremote_cloud::CloudConfig::from_env(),
        },
        store,
        supervisor,
    );
    let console = router(Arc::clone(&app));
    let peer = peer_router(Arc::clone(&app));
    let auth_header = format!("Bearer {token}");
    let missing_id = SessionId::new().to_string();

    // /healthz stays open without a bearer token.
    let res = console
        .clone()
        .oneshot(
            Request::builder()
                .uri("/healthz")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    // /openapi.json, /bots, /push, /github, /skills, /wake, and /recovery all require Bearer auth.
    for (method, uri) in [
        (Method::GET, "/openapi.json".to_string()),
        (Method::GET, "/bots".to_string()),
        (Method::GET, "/bots?include=full".to_string()),
        (Method::GET, "/push/subscriptions".to_string()),
        (Method::GET, "/push/policy".to_string()),
        (Method::GET, "/github/issues".to_string()),
        (Method::GET, "/github/prs".to_string()),
        (Method::GET, "/skills".to_string()),
        (Method::POST, "/skills/toggle".to_string()),
        (Method::GET, "/daemon/status".to_string()),
        (Method::POST, "/daemon/shutdown".to_string()),
        (Method::POST, format!("/sessions/{missing_id}/wake")),
        (Method::GET, format!("/sessions/{missing_id}/recovery")),
        (Method::GET, format!("/sessions/{missing_id}/history")),
    ] {
        let unauth = console
            .clone()
            .oneshot(
                Request::builder()
                    .method(method.clone())
                    .uri(&uri)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED, "{method} {uri}");

        // On a non-machine daemon (or unmounted route like /openapi.json and
        // /daemon/*), peer_router refuses every one of these routes.
        let peer_res = peer
            .clone()
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(&uri)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert!(
            matches!(
                peer_res.status(),
                StatusCode::NOT_FOUND | StatusCode::FORBIDDEN | StatusCode::CONFLICT
            ),
            "peer_router unexpectedly answered {} for {uri}",
            peer_res.status()
        );
    }

    // Authenticated GET /openapi.json serves OpenAPI 3.1.0.
    let spec_res = console
        .clone()
        .oneshot(
            Request::builder()
                .uri("/openapi.json")
                .header(header::AUTHORIZATION, &auth_header)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(spec_res.status(), StatusCode::OK);
    let spec_bytes = to_bytes(spec_res.into_body(), 2 * 1024 * 1024)
        .await
        .unwrap();
    let spec: Value = serde_json::from_slice(&spec_bytes).unwrap();
    assert_eq!(spec["openapi"], "3.1.0");

    // Authenticated POST /bots + GET /bots vs GET /bots?include=full.
    let create_res = console
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/bots")
                .header(header::AUTHORIZATION, &auth_header)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "id": "review-bot",
                        "name": "Review Bot",
                        "handle": "review-bot",
                        "harness_id": "claude",
                        "soul_md": "# Soul\nBe concise.\n",
                        "memory_md": "# Memory\n- ok\n"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(create_res.status(), StatusCode::CREATED);

    let full_res = console
        .clone()
        .oneshot(
            Request::builder()
                .uri("/bots?include=full")
                .header(header::AUTHORIZATION, &auth_header)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(full_res.status(), StatusCode::OK);
    let full_bytes = to_bytes(full_res.into_body(), 2 * 1024 * 1024)
        .await
        .unwrap();
    let full_json: Value = serde_json::from_slice(&full_bytes).unwrap();
    assert_eq!(full_json["bots"][0]["config"]["id"], "review-bot");
    assert_eq!(full_json["bots"][0]["soul_md"], "# Soul\nBe concise.\n");

    // Authenticated /wake and /recovery on missing session return 404.
    let wake_res = console
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/sessions/{missing_id}/wake"))
                .header(header::AUTHORIZATION, &auth_header)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(wake_res.status(), StatusCode::NOT_FOUND);

    let recovery_res = console
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/sessions/{missing_id}/recovery"))
                .header(header::AUTHORIZATION, &auth_header)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(recovery_res.status(), StatusCode::NOT_FOUND);

    // Authenticated /push/policy and /skills answer cleanly on the console router.
    let push_policy_res = console
        .clone()
        .oneshot(
            Request::builder()
                .uri("/push/policy")
                .header(header::AUTHORIZATION, &auth_header)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(push_policy_res.status(), StatusCode::OK);

    assert!(
        !PEER_ROUTES.iter().any(|(_, p, _)| p.starts_with("/daemon")),
        "no /daemon route is ever open to peers"
    );

    // /daemon/status answers behind bearer auth; /daemon/shutdown rejects Desktop mode without force.
    let status_res = console
        .clone()
        .oneshot(
            Request::builder()
                .uri("/daemon/status")
                .header(header::AUTHORIZATION, &auth_header)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(status_res.status(), StatusCode::OK);
    let status_bytes = to_bytes(status_res.into_body(), 64 * 1024).await.unwrap();
    let status_json: Value = serde_json::from_slice(&status_bytes).unwrap();
    assert_eq!(status_json["mode"], "desktop");
    assert_eq!(status_json["browser_hosted"], false);

    let refused_stop = console
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/daemon/shutdown")
                .header(header::AUTHORIZATION, &auth_header)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(refused_stop.status(), StatusCode::CONFLICT);

    let forced_stop = console
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/daemon/shutdown")
                .header(header::AUTHORIZATION, &auth_header)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "force": true, "reason": "unit_test" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(forced_stop.status(), StatusCode::ACCEPTED);
    assert_eq!(
        app.shutdown_tx.borrow().as_deref(),
        Some("unit_test"),
        "shutdown watch channel should record reason"
    );

    assert!(
        !PEER_ROUTES.iter().any(|(_, p, _)| p.starts_with("/cloud")),
        "no /cloud route is ever open to peers"
    );
    let skills_res = console
        .clone()
        .oneshot(
            Request::builder()
                .uri("/skills")
                .header(header::AUTHORIZATION, &auth_header)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(skills_res.status(), StatusCode::OK);

    // /cloud/trust round-trips behind bearer auth.
    let trust_get = console
        .clone()
        .oneshot(
            Request::builder()
                .uri("/cloud/trust")
                .header(header::AUTHORIZATION, &auth_header)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(trust_get.status(), StatusCode::OK);
    let trust_put = console
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri("/cloud/trust")
                .header(header::AUTHORIZATION, &auth_header)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "allow_remote_control": false,
                        "accept_browser_sync": false,
                        "auto_rerun_plugin_commands": false,
                        "require_plugin_sha256": true
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(trust_put.status(), StatusCode::OK);
    let trust_bytes = to_bytes(trust_put.into_body(), 64 * 1024).await.unwrap();
    let trust_json: Value = serde_json::from_slice(&trust_bytes).unwrap();
    assert_eq!(trust_json["allow_remote_control"], false);
    assert_eq!(trust_json["require_plugin_sha256"], true);
}

#[test]
fn an_absent_cursor_is_a_full_replay_and_a_garbage_one_is_invalid() {
    assert!(matches!(after_cursor(""), Cursor::Absent));
    assert!(matches!(after_cursor("x=1&y=2"), Cursor::Absent));
    assert!(matches!(after_cursor("after=41"), Cursor::Seq(41)));
    assert!(matches!(after_cursor("x=1&after=7"), Cursor::Seq(7)));
    // A present-but-garbage cursor must not fold into "absent": that
    // silently replayed the whole history to a struggling client.
    assert!(matches!(after_cursor("after=oops"), Cursor::Invalid));
    assert!(matches!(after_cursor("after="), Cursor::Invalid));
    assert!(matches!(after_cursor("after"), Cursor::Invalid));
    assert!(matches!(after_cursor("after=-1"), Cursor::Invalid));
    assert!(matches!(after_cursor("after=41x"), Cursor::Invalid));
}

/// Ids to try the filter with: a private chat, a synced one, one that is gone.
fn three_chats() -> ([String; 3], impl Fn(&str) -> Named) {
    let ids = [(); 3].map(|()| SessionId::new().to_string());
    let [private, synced, _] = ids.clone();
    let chat = move |id: &str| match id {
        _ if id == private => Named::Private,
        _ if id == synced => Named::Shown,
        _ if SessionId::parse(id).is_some() => Named::Unknown,
        _ => Named::Other,
    };
    (ids, chat)
}

/// What a peer reads of this computer names only chats it may know of.
#[test]
fn a_private_chats_id_is_taken_out_wherever_it_stands() {
    let ([private, synced, gone], chat) = three_chats();
    let mut answer = json!({
        "questions": [
            {"id": "q-1", "session_id": private},
            {"id": "q-2", "session_id": synced},
            {"id": "q-3", "session_id": null},
            {"id": "q-4", "session_id": gone},
        ],
        "rule": {"id": gone, "last_chat": private, "runs": [
            {"id": gone, "chat": private}, {"id": gone, "chat": gone}, {"chat": synced},
        ]},
        "receipt": {"status": "completed", "result": {"id": private, "title": "t"}},
        "chats": [{"id": private, "title": "t"}, {"id": synced, "mentioned_chats": [private, gone]}],
        "a_field_of_tomorrow": private,
        "and_a_list": ["one", private],
        "by_chat": {private.clone(): 1, synced.clone(): 2},
        "allowed_chat_ids": ["-100123"],
        "last_error": format!("no session {private}"),
        "note": format!("a bot wrote {private}"),
        "content": {"rows": [{"session_id": private}]},
    });
    hide_chats(&mut answer, false, &chat);
    assert_eq!(
        answer,
        json!({
            "questions": [
                {"id": "q-1"},
                {"id": "q-2", "session_id": synced},
                {"id": "q-3", "session_id": null},
                {"id": "q-4"},
            ],
            "rule": {"id": gone, "runs": [{"id": gone}, {"id": gone}, {"chat": synced}]},
            "receipt": {"status": "completed"},
            "chats": [{"id": synced, "mentioned_chats": []}],
            "and_a_list": ["one"],
            "by_chat": {synced.clone(): 2},
            "allowed_chat_ids": ["-100123"],
            "last_error": "no session private",
            "note": format!("a bot wrote {private}"),
            "content": {"rows": [{"session_id": private}]},
        })
    );
    let mut log = json!({"lines": [format!("Took over from {private}")]});
    hide_chats(&mut log, true, &chat);
    assert_eq!(log, json!({"lines": ["Took over from private"]}));
}

/// A chat that is gone is known only by the name of the field, so every
/// record a peer reads must name its chats like this.
#[test]
fn a_field_that_holds_a_chat_is_known_by_its_name() {
    for name in [
        "chat",
        "last_chat",
        "chat_id",
        "session_id",
        "started_session_id",
        "target_session_id",
        "parent_session_id",
        "rma_session_id",
        "mentioned_chats",
    ] {
        assert!(names_a_chat(name), "{name}");
    }
    for name in [
        "id",
        "bot_id",
        "run_id",
        "chat_title",
        "sessions_seen",
        "harness_session_ref",
    ] {
        assert!(!names_a_chat(name), "{name}");
    }
}

#[test]
fn a_private_chats_id_is_taken_out_of_the_words_of_a_log() {
    let (private, other) = (SessionId::new().to_string(), SessionId::new().to_string());
    let hide = |text: &str| without_ids(text, &|id: &str| id == private);
    let line = format!("é-1,{private},Took over from {private}-{other} (pr-1)\r\n{private}");
    assert_eq!(
        hide(&line),
        format!("é-1,private,Took over from private-{other} (pr-1)\r\nprivate")
    );
    for plain in ["", "-", "a-b", "12345678-", &other] {
        assert_eq!(hide(plain), plain);
    }
}

/// In a limited bot's chat the address comes back and nobody is asked. The
/// address here is one RMA refuses to fetch, so an answer means no fetch.
#[tokio::test]
async fn a_limited_bots_chat_asks_no_site_and_draws_no_page_unasked() {
    use axum::body::to_bytes;
    use tower::ServiceExt;

    let dir = tempfile::TempDir::new().unwrap();
    let store = openremote_core::Store::open(dir.path().to_path_buf()).unwrap();
    let store = Arc::new(std::sync::Mutex::new(store));
    let supervisor = crate::supervisor::Supervisor::new(
        Arc::clone(&store),
        crate::registry::HarnessRegistry::none(),
    );
    let app = App::assemble(
        crate::app::AppOptions {
            data_dir: dir.path().to_path_buf(),
            token: "t".into(),
            cloud: openremote_cloud::CloudConfig::from_env(),
        },
        Arc::clone(&store),
        supervisor,
    );
    let chat_of = |bot: &str, limited: bool| {
        let mut config = openremote_bots::BotConfig::new(bot, bot, bot, "codex").unwrap();
        config.isolated_computer = limited;
        app.bots.store.create_bot(&config, "", "").unwrap();
        let chat: openremote_core::Session = serde_json::from_value(json!({
            "id": SessionId::new(), "harness": "codex", "status": "idle", "created_at": 1,
            "updated_at": 1, "next_turn": 0, "bot_id": bot,
            "permission_mode": "bypass_permissions",
        }))
        .unwrap();
        let id = chat.id.to_string();
        store.lock().unwrap().expect_session(chat);
        id
    };
    let (free, kept) = (chat_of("free", false), chat_of("kept", true));
    let page_of = |bot: Option<&str>, chat: Option<&String>| {
        let content = json!({"entry": "index.html", "files": {"index.html": "<p>x</p>"}});
        let made = app.bots.artifacts.create(
            openremote_bots::ArtifactKind::Page,
            "Page",
            "me",
            bot.map(String::from),
            chat.cloned(),
            content,
        );
        made.unwrap().meta.id
    };
    let console = router(Arc::clone(&app));
    let get = |uri: String| {
        let asked = Request::builder()
            .uri(uri)
            .header(header::AUTHORIZATION, "Bearer t")
            .body(Body::empty())
            .unwrap();
        let answer = console.clone().oneshot(asked);
        async move {
            let answer = answer.await.unwrap();
            let status = answer.status();
            let bytes = to_bytes(answer.into_body(), 64 * 1024).await.unwrap();
            (status, serde_json::from_slice::<Value>(&bytes).unwrap())
        }
    };

    let link = "/link-preview?url=http%3A%2F%2F127.0.0.1%3A9%2Fa";
    let quiet = json!({"url": "http://127.0.0.1:9/a", "site": "127.0.0.1"});
    let limited = get(format!("{link}&chat={kept}")).await;
    assert_eq!(limited, (StatusCode::OK, quiet.clone()));
    assert_eq!(get(link.into()).await, (StatusCode::OK, quiet));
    let asked = get(format!("{link}&chat={free}")).await;
    assert_eq!(asked.0, StatusCode::BAD_GATEWAY);

    let mine = page_of(None, None);
    let gone = SessionId::new().to_string();
    for (page, chat, on_click) in [
        (&mine, Some(&kept), true),
        (&mine, Some(&free), false),
        (&mine, None, false),
        (&page_of(Some("free"), Some(&free)), None, false),
        // A list shows them too, in no chat at all.
        (&page_of(Some("kept"), None), None, true),
        (&page_of(None, Some(&kept)), None, true),
        (&page_of(Some("free"), Some(&gone)), None, true),
        (&page_of(Some("nobody"), None), None, true),
    ] {
        let asked = chat.map_or(String::new(), |chat| format!("?chat={chat}"));
        let (status, shown) = get(format!("/artifacts/{page}{asked}")).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(shown["page_on_click"], on_click, "{shown}");
    }
}

/// Settings > Context: one whole answer at a time, and only from here.
#[tokio::test]
async fn put_requires_three_booleans() {
    use axum::body::to_bytes;
    use tower::ServiceExt;

    let dir = tempfile::TempDir::new().unwrap();
    let store = Arc::new(std::sync::Mutex::new(
        openremote_core::Store::open(dir.path().to_path_buf()).unwrap(),
    ));
    let supervisor = crate::supervisor::Supervisor::new(
        Arc::clone(&store),
        crate::registry::HarnessRegistry::none(),
    );
    let app = App::assemble(
        crate::app::AppOptions {
            data_dir: dir.path().to_path_buf(),
            token: "token".into(),
            cloud: openremote_cloud::CloudConfig::from_env(),
        },
        store,
        supervisor,
    );
    let ask = |method: Method, body: Option<Value>| {
        let console = router(Arc::clone(&app));
        async move {
            let request = Request::builder()
                .method(method)
                .uri("/agent-context")
                .header("authorization", "Bearer token")
                .header("content-type", "application/json")
                .body(body.map_or_else(Body::empty, |body| Body::from(body.to_string())))
                .unwrap();
            let answer = console.oneshot(request).await.unwrap();
            let status = answer.status();
            let bytes = to_bytes(answer.into_body(), 64 * 1024).await.unwrap();
            let said = serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null);
            (status, said)
        }
    };
    let defaults = json!({"tab_notes": true, "plugin_instructions": true, "add_servers": false});
    let fresh = json!({"current": defaults, "defaults": defaults});
    assert_eq!(ask(Method::GET, None).await, (StatusCode::OK, fresh));

    for bad in [
        json!({}),
        json!({"add_servers": true}),
        json!({"tab_notes": true, "plugin_instructions": true}),
        json!({"tab_notes": true, "plugin_instructions": true, "add_servers": null}),
        json!({"tab_notes": true, "plugin_instructions": true, "add_servers": "yes"}),
        json!({"tab_notes": true, "plugin_instructions": true, "add_servers": true, "more": 1}),
    ] {
        let (status, _) = ask(Method::PUT, Some(bad.clone())).await;
        assert!(status.is_client_error(), "{bad}: {status}");
        assert_eq!(
            app.supervisor.agent_context(),
            openremote_core::AgentContext::default(),
            "{bad}"
        );
    }

    let wanted = json!({"tab_notes": false, "plugin_instructions": false, "add_servers": true});
    let (status, said) = ask(Method::PUT, Some(wanted.clone())).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(said, json!({"current": wanted, "defaults": defaults}));
    assert_eq!(ask(Method::GET, None).await.1, said);
    // Nothing else moved with it.
    assert!(!app.supervisor.integration_level().is_direct());
}

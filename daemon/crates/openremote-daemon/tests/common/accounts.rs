//! Added accounts with made-up logins, as a finished sign-in leaves them.

use std::path::PathBuf;

use openremote_core::fsx::{create_private_dir, write_private};
use serde_json::{Value, json};

use super::TestDaemon;

/// The files of a login to `app`, and who RMA noted down for it.
fn login(app: &str) -> (Vec<(&'static str, Value)>, &'static str) {
    match app {
        "grok" => (
            vec![
                (
                    "auth.json",
                    json!({"https://auth.x.ai::made-up-client": {
                        "key": "made-up", "refresh_token": "made-up", "user_id": "someone",
                    }}),
                ),
                (
                    "models_cache.json",
                    json!({"models": {"grok-account-model": {"info": {"name": "Account"}}}}),
                ),
            ],
            "user:someone",
        ),
        "pi" => (
            vec![
                (
                    "auth.json",
                    json!({"openai": {
                        "type": "oauth", "access": "made-up", "refresh": "made-up",
                        "clientId": "made-up-client",
                    }}),
                ),
                (
                    "rma-identity.json",
                    json!({"iss": "issuer", "sub": "someone", "clientId": "made-up-client"}),
                ),
            ],
            "issuer|someone",
        ),
        "claude" => (
            vec![(
                ".claude.json",
                json!({"oauthAccount": {"accountUuid": "someone", "organizationUuid": "team"}}),
            )],
            "someone:team",
        ),
        // The fixture answers with this file when it is asked who is signed in.
        "opencode" => (
            vec![(
                "opencode.db",
                json!([{
                    "id": "made-up", "integrationID": "openai", "active": true,
                    "value": {"type": "oauth", "metadata": {"orgID": "someone"}},
                }]),
            )],
            "org:someone",
        ),
        _ => panic!("no made-up login for {app}"),
    }
}

/// Signs one account called "Work" in to `app`: its ID, and its folder.
pub fn signed_in(daemon: &TestDaemon, app: &str) -> (String, PathBuf) {
    let id = uuid::Uuid::new_v4().to_string();
    let root = daemon.data_dir().join("app-accounts").join(app);
    let home = root.join("homes").join(&id);
    create_private_dir(&home).unwrap();
    let (files, identity) = login(app);
    for (name, content) in files {
        write_private(&home.join(name), content.to_string().as_bytes()).unwrap();
    }
    let mut registry = serde_json::Map::new();
    registry.insert(
        id.clone(),
        json!({"label": "Work", "provider_identity": identity, "connected": true}),
    );
    let registry = Value::Object(registry).to_string();
    write_private(&root.join("registry.json"), registry.as_bytes()).unwrap();
    (id, home)
}

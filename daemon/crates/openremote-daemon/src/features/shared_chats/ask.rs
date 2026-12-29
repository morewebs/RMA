//! A teammate's side: this computer seals the question, the gateway checks
//! that the account may read the share and passes it on, and only this
//! computer can open the answer. The web console does the same in the page.

use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use openremote_cloud::identity::Identity;
use openremote_cloud::link;
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use super::refusal;
use crate::app::App;

/// Longer than the gateway waits for the sharing computer.
const ANSWER_WITHIN: Duration = Duration::from_secs(40);
const MAX_ANSWER: usize = 512 * 1024;
const MAX_QUESTION: usize = 2048;
/// What fits in the one message a question is sealed in.
const MAX_ACT: usize = 65_000;

#[derive(Deserialize)]
pub(super) struct Ask {
    team: Uuid,
    share: Uuid,
    /// The sharing computer's public key, as the team's list gives it.
    key: String,
    question: Value,
}

/// `POST /cloud/shared-chats/ask`: reads.
pub(super) async fn ask(State(app): State<Arc<App>>, Json(ask): Json<Ask>) -> Response {
    send(&app, ask, "read", MAX_QUESTION).await
}

/// `POST /cloud/shared-chats/act`: writes in a chat that is handed to this
/// account, or answers its App.
pub(super) async fn act(State(app): State<Arc<App>>, Json(ask): Json<Ask>) -> Response {
    send(&app, ask, "act", MAX_ACT).await
}

async fn send(app: &App, ask: Ask, way: &str, most: usize) -> Response {
    let unread = || {
        refusal(
            StatusCode::BAD_GATEWAY,
            "unreadable",
            "The answer could not be read. Try again.",
        )
    };
    let question = ask.question.to_string();
    let owner = URL_SAFE_NO_PAD.decode(&ask.key).unwrap_or_default();
    if way == "act" && question.len() > most {
        return refusal(
            StatusCode::PAYLOAD_TOO_LARGE,
            "too_long",
            "This message is too long for a teammate's chat.",
        );
    }
    if owner.len() != 32 || question.len() > most {
        return refusal(
            StatusCode::BAD_REQUEST,
            "invalid",
            "The question could not be read.",
        );
    }
    let token = match app.cloud.account_token().await {
        Ok(token) => token,
        Err(err) => return crate::cloud_http::teams_sign_in(err),
    };
    // A key for this question alone: the gateway says whose it is.
    let me = Identity::generate();
    let sealed = me.private_key().and_then(|key| {
        link::ask_share(&key, &owner, ask.share.as_bytes(), question.as_bytes()).ok()
    });
    let Some((link, sealed)) = sealed else {
        return unread();
    };
    let url = format!(
        "{}/teams/{}/shares/{}/{way}",
        app.cloud.config().api_base,
        ask.team,
        ask.share
    );
    let body = json!({"key": me.noise_public, "payload": URL_SAFE_NO_PAD.encode(sealed)});
    let bearer = format!("Bearer {token}");
    let answer = app
        .cloud
        .http()
        .request_sized(
            ANSWER_WITHIN,
            MAX_ANSWER,
            "POST",
            &url,
            &[("authorization", bearer.as_str())],
            Some(("application/json", body.to_string().into_bytes())),
        )
        .await;
    let answer = match answer {
        Ok(answer) => answer,
        Err(_) => {
            return refusal(
                StatusCode::BAD_GATEWAY,
                "unreachable",
                "moreweb could not be reached. Check your connection.",
            );
        }
    };
    if answer.status != 200 {
        let said = answer.json();
        return refusal(
            StatusCode::from_u16(answer.status).unwrap_or(StatusCode::BAD_GATEWAY),
            said["error"].as_str().unwrap_or("refused"),
            said["message"]
                .as_str()
                .unwrap_or("The chat could not be read."),
        );
    }
    let opened = link::open_share(link, &answer.body)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
    match opened {
        Some(answer) => Json(answer).into_response(),
        None => unread(),
    }
}

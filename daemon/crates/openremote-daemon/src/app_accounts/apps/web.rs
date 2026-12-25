//! What an adapter asks an App's service itself.

use std::time::Duration;

use openremote_core::EndpointSecret;
use reqwest::{Client, redirect::Policy};

const LIMIT: Duration = Duration::from_secs(15);

/// The status and the body `url` answers, or `None` when there is no whole
/// answer of at most `most` bytes. `key` is sent to that address only.
pub(super) async fn get(
    url: &str,
    key: Option<&EndpointSecret>,
    most: usize,
) -> Option<(u16, Vec<u8>)> {
    let client = Client::builder()
        .https_only(true)
        .redirect(Policy::none())
        .timeout(LIMIT)
        .user_agent("RMA")
        .build()
        .ok()?;
    let mut request = client.get(url);
    if let Some(key) = key {
        request = request.bearer_auth(key.expose_secret());
    }
    let mut response = request.send().await.ok()?;
    let status = response.status().as_u16();
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if body.len() + chunk.len() > most {
            return None;
        }
        body.extend_from_slice(&chunk);
    }
    Some((status, body))
}

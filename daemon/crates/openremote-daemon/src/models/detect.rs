//! Model servers already running on this computer, looked for only while the
//! connect screen is open. No key is sent.

use std::time::Duration;

use openremote_cloud::https::Http;
use openremote_core::address::ApiRoot;
use serde::Serialize;

const USUAL: [(&str, &str); 2] = [
    ("Ollama", "http://localhost:11434/v1"),
    ("LM Studio", "http://localhost:1234/v1"),
];
const PATIENCE: Duration = Duration::from_millis(1500);

#[derive(Debug, PartialEq, Serialize)]
pub(crate) struct LocalServer {
    pub name: String,
    pub base_url: String,
    pub model_count: usize,
}

/// The servers found, without those already connected.
pub(crate) async fn servers(http: &Http, connected: &[String]) -> Vec<LocalServer> {
    look(http, &USUAL, connected).await
}

/// What an address on a usual port is called, if it is one.
pub(crate) fn usual_name(root: &ApiRoot) -> Option<&'static str> {
    let host = root.host();
    USUAL
        .into_iter()
        .find(|(_, address)| {
            let port = address.trim_end_matches("/v1").rsplit(':').next();
            port.is_some_and(|port| host.rsplit(':').next() == Some(port))
        })
        .map(|(name, _)| name)
}

async fn look(http: &Http, places: &[(&str, &str)], connected: &[String]) -> Vec<LocalServer> {
    let taken: Vec<String> = connected
        .iter()
        .filter_map(|address| ApiRoot::saved(address).ok())
        .map(|root| same_computer(&root))
        .collect();
    let asked = places.iter().map(|(name, address)| async {
        let root = ApiRoot::saved(address).ok()?;
        if taken.contains(&same_computer(&root)) {
            return None;
        }
        let answer = http
            .request_within(PATIENCE, "GET", &root.url("models"), &[], None)
            .await
            .ok()?;
        if answer.status != 200 {
            return None;
        }
        Some(LocalServer {
            name: name.to_string(),
            base_url: root.to_saved(),
            model_count: super::listing::read(&answer.body)?.len(),
        })
    });
    futures_util::future::join_all(asked)
        .await
        .into_iter()
        .flatten()
        .collect()
}

/// This computer has several names for itself.
fn same_computer(root: &ApiRoot) -> String {
    root.origin()
        .replace("127.0.0.1", "localhost")
        .replace("[::1]", "localhost")
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::routing::get;

    #[tokio::test]
    async fn a_running_server_is_found_once_and_not_when_it_is_connected() {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let app = axum::Router::new().route(
            "/v1/models",
            get(|| async { r#"{"data":[{"id":"a"},{"id":"b"}]}"# }),
        );
        tokio::spawn(async move { axum::serve(listener, app).await });
        let here = format!("http://127.0.0.1:{port}/v1");
        let places = [
            ("Here", here.as_str()),
            ("Nothing", "http://127.0.0.1:9/v1"),
        ];
        let http = Http::new();
        assert_eq!(
            look(&http, &places, &[]).await,
            [LocalServer {
                name: "Here".into(),
                base_url: here.clone(),
                model_count: 2
            }]
        );
        let connected = [format!("http://localhost:{port}")];
        assert_eq!(look(&http, &places, &connected).await, []);
    }

    #[test]
    fn a_usual_port_names_the_server() {
        let name = |address| usual_name(&ApiRoot::saved(address).unwrap());
        assert_eq!(name("http://192.168.1.5:11434"), Some("Ollama"));
        assert_eq!(name("http://localhost:1234/v1"), Some("LM Studio"));
        assert_eq!(name("http://localhost:4000"), None);
    }
}

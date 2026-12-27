//! The request a limit rule sends. The user typed its address, so one on this
//! computer or its network is fine. A cloud's own metadata addresses never
//! are, and an answer that points elsewhere is not followed.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::time::Duration;

use openremote_bots::reliability::{validate_remote_target_url, validate_resolved_ip};
use openremote_cloud::https::{Http, HttpError};

use super::LimitRule;

const ANSWER_IN: Duration = Duration::from_secs(10);
pub(crate) const METHODS: [&str; 5] = ["GET", "POST", "PUT", "PATCH", "DELETE"];
/// These belong to the connection itself.
const NOT_YOURS: [&str; 5] = [
    "host",
    "connection",
    "content-length",
    "transfer-encoding",
    "upgrade",
];

/// The address's host, which may be shown. The rest of it can hold a key.
pub(crate) fn host_of(url: &str) -> String {
    let parsed = reqwest::Url::parse(url).ok();
    let host = parsed.as_ref().and_then(|url| url.host_str());
    host.unwrap_or("its address").to_string()
}

/// Scheme, host and port: whom a header's value may go to.
pub(crate) fn origin_of(url: &str) -> Option<String> {
    let url = reqwest::Url::parse(url).ok()?;
    Some(url.origin().ascii_serialization())
}

fn target(url: &str) -> Result<(String, u16, Vec<String>), String> {
    let parsed = reqwest::Url::parse(url.trim())
        .map_err(|_| "The address must start with http:// or https://.".to_string())?;
    let typed = parsed
        .host_str()
        .unwrap_or_default()
        .trim_matches(['[', ']'])
        .to_string();
    let allowed = vec![typed];
    // As it is sent, so what is checked and what is reached are the same.
    let (host, port) = validate_remote_target_url(parsed.as_str(), &allowed)
        .map_err(|why| format!("RMA cannot send to this address: {why}"))?;
    Ok((host, port, allowed))
}

pub(crate) fn check(url: &str, method: &str) -> Result<(), String> {
    if !METHODS.contains(&method) {
        return Err(format!("The method must be one of {}.", METHODS.join(", ")));
    }
    target(url).map(|_| ())
}

pub(crate) fn check_header(name: &str, value: &str) -> Result<(), String> {
    if reqwest::header::HeaderName::from_bytes(name.as_bytes()).is_err() {
        return Err(format!("'{name}' is not a header name."));
    }
    if NOT_YOURS.contains(&name.to_ascii_lowercase().as_str()) {
        return Err(format!("RMA sets the header {name} itself."));
    }
    if value.is_empty() || reqwest::header::HeaderValue::from_str(value).is_err() {
        return Err(format!("The header {name} needs a value on one line."));
    }
    Ok(())
}

/// Sends it, and answers with the status. An error is in words for the chat,
/// and names nothing but the host.
pub(crate) async fn send(
    rule: &LimitRule,
    headers: BTreeMap<String, String>,
) -> Result<u16, String> {
    match tokio::time::timeout(ANSWER_IN, send_now(rule, headers)).await {
        Ok(answer) => answer,
        Err(_) => Err("it did not answer in 10 seconds".into()),
    }
}

async fn send_now(rule: &LimitRule, headers: BTreeMap<String, String>) -> Result<u16, String> {
    let (host, port, allowed) = target(&rule.url)?;
    let url = reqwest::Url::parse(rule.url.trim()).map_err(|_| "it is no address".to_string())?;
    let mut found: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), port))
        .await
        .map_err(|_| "its address was not found".to_string())?
        .collect();
    if let Some(bad) = found
        .iter()
        .find(|addr| validate_resolved_ip(&host, port, addr.ip(), &allowed).is_err())
    {
        return Err(format!("RMA does not send to {}", bad.ip()));
    }
    // "localhost" is both, and most servers listen on the older one.
    found.sort_by_key(|addr| !addr.is_ipv4());
    let own_type = headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("content-type"))
        .map(|(_, value)| value.clone());
    let sent: Vec<(&str, &str)> = headers
        .iter()
        .filter(|(name, _)| !name.eq_ignore_ascii_case("content-type"))
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    let body = rule.body.as_deref().filter(|body| !body.is_empty());
    let kind = own_type.unwrap_or_else(|| {
        let json = body.is_some_and(|b| serde_json::from_str::<serde_json::Value>(b).is_ok());
        if json {
            "application/json"
        } else {
            "text/plain"
        }
        .into()
    });
    let http = Http::new();
    for addr in found {
        let answer = http
            .request_to(
                ANSWER_IN,
                addr,
                &rule.method,
                url.as_str(),
                &sent,
                body.map(|body| (kind.as_str(), body.as_bytes().to_vec())),
            )
            .await;
        match answer {
            Ok(answer) => return Ok(answer.status),
            Err(HttpError::Connect(_)) => {}
            Err(HttpError::Timeout) => return Err("it did not answer in 10 seconds".into()),
            Err(_) => return Err("the connection broke off".into()),
        }
    }
    Err("nothing answers there".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_of_your_own_is_fine_and_a_clouds_inside_is_not() {
        for url in [
            "http://localhost:8080/limit",
            "http://127.0.0.1:9/x?key=1",
            "http://[::1]:8080/",
            "https://example.com/hook",
            "http://192.168.1.20/",
        ] {
            assert_eq!(check(url, "POST"), Ok(()), "{url}");
        }
        for url in [
            "http://169.254.169.254/latest/meta-data",
            // The same address, written as one number.
            "http://2852039166/",
            "http://metadata.google.internal/",
            "http://[::ffff:169.254.169.254]/",
            "ftp://example.com/",
            "http://user:pass@example.com/",
            "example.com",
            "",
        ] {
            assert!(check(url, "POST").is_err(), "{url}");
        }
        assert!(check("https://example.com/", "BREW").is_err());
    }

    #[test]
    fn headers_that_belong_to_the_connection_are_refused() {
        assert_eq!(check_header("Authorization", "Bearer x"), Ok(()));
        for (name, value) in [
            ("Host", "x"),
            ("content-length", "1"),
            ("bad name", "x"),
            ("X-Key", ""),
            ("X-Key", "a\r\nX-Other: b"),
        ] {
            assert!(check_header(name, value).is_err(), "{name}");
        }
    }

    #[test]
    fn only_the_host_of_an_address_is_shown() {
        assert_eq!(
            host_of("https://hooks.example.com/k/SECRET?t=1"),
            "hooks.example.com"
        );
        assert_eq!(
            origin_of("https://a.example:8443/x"),
            Some("https://a.example:8443".into())
        );
        assert_ne!(
            origin_of("http://a.example/"),
            origin_of("https://a.example/")
        );
    }
}

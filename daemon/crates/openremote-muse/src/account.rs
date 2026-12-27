//! Who Muse is signed in as, signing in and out, and what a plan has left.
//! All of it goes through Muse, which keeps its own login: RMA reads no
//! token. These calls are experimental in the protocol, so a Muse without
//! them answers with an error, not with a guess.

use openremote_harness::{AccountLaunch, DriverError, Resolution};
use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::rpc::{Connection, Incoming, Open};

/// Which login Muse runs on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignIn {
    Out,
    Browser,
    Key,
    /// `META_API_KEY` of the environment, which wins over a saved login.
    EnvKey,
    /// The person's own setup reaches a model without a login.
    NotNeeded,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub sign_in: SignIn,
    /// Muse's own words for whose login it is.
    pub label: Option<String>,
}

/// Where the person signs in, and the code that page asks for or shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    pub url: String,
    pub code: Option<String>,
}

async fn ask(
    resolution: &Resolution,
    account: Option<&AccountLaunch>,
    method: &str,
) -> Result<Value, DriverError> {
    let (connection, _incoming) = Connection::open(resolution, Open::question(account)).await?;
    let answer = connection.call(method, json!({})).await;
    let _ = connection.close().await;
    answer
}

pub async fn account(
    resolution: &Resolution,
    account: Option<&AccountLaunch>,
) -> Result<Account, DriverError> {
    account_from(&ask(resolution, account, "account/read").await?)
}

fn account_from(answer: &Value) -> Result<Account, DriverError> {
    let sign_in = match answer["state"].as_str() {
        Some("loggedOut") if answer["credentialRequired"] == false => SignIn::NotNeeded,
        Some("loggedOut") => SignIn::Out,
        Some("accountLogin") => SignIn::Browser,
        Some("apiKey") => SignIn::Key,
        Some("envKey") => SignIn::EnvKey,
        _ => {
            return Err(DriverError::Protocol(
                "Muse Code did not say how it is signed in".into(),
            ));
        }
    };
    Ok(Account {
        sign_in,
        label: answer["label"].as_str().map(String::from),
    })
}

/// What the plan has left: `usage`, `tierName` and `subscriptionActive`, as
/// Muse answers them.
pub async fn usage(
    resolution: &Resolution,
    account: Option<&AccountLaunch>,
) -> Result<Value, DriverError> {
    let (connection, _incoming) = Connection::open(resolution, Open::question(account)).await?;
    let answer = match connection.call("usage/refresh", json!({})).await {
        // An older Muse only has what its last turn told it.
        Err(DriverError::Harness(_)) => connection.call("usage/read", json!({})).await,
        answer => answer,
    };
    let _ = connection.close().await;
    answer
}

pub async fn sign_out(
    resolution: &Resolution,
    account: Option<&AccountLaunch>,
) -> Result<(), DriverError> {
    ask(resolution, account, "account/logout").await.map(|_| ())
}

/// Sign in. `show` gets Meta's page, and a key from `keys` signs in with that
/// key instead. Dropping this gives the sign-in up. An error is in words of
/// our own: Muse's could name the person or repeat the key.
pub async fn sign_in(
    resolution: &Resolution,
    account: Option<&AccountLaunch>,
    keys: &mut mpsc::Receiver<String>,
    show: impl FnOnce(Page),
) -> Result<(), &'static str> {
    let unfinished = |_: DriverError| UNFINISHED;
    let (connection, mut incoming) = Connection::open(resolution, Open::question(account))
        .await
        .map_err(unfinished)?;
    let ended = async {
        let started = connection
            .call("account/loginStart", json!({"type": "deviceCode"}))
            .await
            .map_err(unfinished)?;
        show(page(&started).ok_or(UNFINISHED)?);
        let mut keys_come = true;
        loop {
            tokio::select! {
                said = incoming.recv() => match said {
                    Some(Incoming::Said { method, params }) if method == "account/loginCompleted" => {
                        return outcome(&params);
                    }
                    Some(Incoming::Closed) | None => return Err(UNFINISHED),
                    Some(_) => {}
                },
                key = keys.recv(), if keys_come => match key {
                    Some(key) => {
                        let _ = connection.call("account/loginCancel", json!({})).await;
                        let params = json!({"type": "apiKey", "apiKey": key.trim()});
                        return connection
                            .call("account/loginStart", params)
                            .await
                            .map(|_| ())
                            .map_err(|_| "Meta did not take this key. Check it and try again.");
                    }
                    None => keys_come = false,
                },
            }
        }
    }
    .await;
    let _ = connection.close().await;
    ended
}

const UNFINISHED: &str = "Muse Code could not finish the sign-in. Try again.";

fn page(started: &Value) -> Option<Page> {
    let url = started["verificationUrl"]
        .as_str()
        .filter(|url| url.starts_with("https://"))?;
    Some(Page {
        url: url.to_string(),
        code: started["userCode"].as_str().map(String::from),
    })
}

fn outcome(params: &Value) -> Result<(), &'static str> {
    Err(match params["outcome"].as_str() {
        Some("granted") => return Ok(()),
        Some("denied") => "Meta did not allow this sign-in.",
        Some("expired") => "The code ran out. Try again.",
        Some("cancelled") => "Sign-in cancelled.",
        _ => UNFINISHED,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_login_is_told_apart() {
        for (state, required, expected) in [
            ("loggedOut", true, SignIn::Out),
            ("loggedOut", false, SignIn::NotNeeded),
            ("accountLogin", true, SignIn::Browser),
            ("apiKey", true, SignIn::Key),
            ("envKey", true, SignIn::EnvKey),
        ] {
            let answer = json!({"state": state, "credentialRequired": required});
            assert_eq!(account_from(&answer).unwrap().sign_in, expected);
        }
        assert!(account_from(&json!({"state": "passkey"})).is_err());
    }

    #[test]
    fn only_a_granted_login_counts() {
        assert!(outcome(&json!({"outcome": "granted"})).is_ok());
        for (ended, words) in [
            ("denied", "did not allow"),
            ("expired", "ran out"),
            ("cancelled", "cancelled"),
            ("failed", "could not finish"),
            ("something new", "could not finish"),
        ] {
            let said = json!({"outcome": ended, "message": "someone@example.test"});
            let error = outcome(&said).unwrap_err();
            assert!(error.contains(words) && !error.contains('@'), "{error}");
        }
    }

    #[test]
    fn the_page_is_a_secure_one() {
        let good = json!({"verificationUrl": "https://auth.meta.ai/device", "userCode": "AB-12"});
        assert_eq!(page(&good).unwrap().code.as_deref(), Some("AB-12"));
        assert!(page(&json!({"verificationUrl": "http://auth.meta.ai"})).is_none());
        assert!(page(&json!({})).is_none());
    }
}

//! Open-source Sign in with ChatGPT: public-client OAuth with loopback PKCE.
//! Credential storage, active account selection, and refresh serialization
//! belong to the supervisor. This module never logs tokens or callback URLs.

use std::collections::HashMap;
use std::future::IntoFuture;
use std::net::{Ipv4Addr, TcpListener};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::{
    Router,
    extract::State,
    http::{HeaderMap, HeaderValue, StatusCode, Uri, header},
    response::{Html, IntoResponse, Response},
    routing::get,
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use reqwest::{Client, Url};
use ring::{
    rand::{SecureRandom, SystemRandom},
    signature::{RSA_PKCS1_2048_8192_SHA256, RsaPublicKeyComponents},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use tokio::sync::oneshot;
use tokio::time::{Instant, timeout, timeout_at};

pub const APP_NAME: &str = "RMA";
pub const DIRECT_SCOPE: &str = "chatgpt.tokens.use.direct";
pub const ISSUER: &str = "https://auth.openai.com";
const DISCOVERY: &str = "https://auth.openai.com/.well-known/openid-configuration";
const AUTHORIZE: &str = "https://auth.openai.com/api/accounts/authorize";
const TOKEN: &str = "https://auth.openai.com/api/accounts/oauth/token";
const JWKS: &str = "https://auth.openai.com/.well-known/jwks.json";
const RESOURCE: &str = "https://api.openai.com/v1";
const MODELS: &str = "https://api.openai.com/v1/models";
const CALLBACK: &str = "/auth/callback";
const DYNAMIC_CLIENT: &str = "dynamic_agent_client";
const REQUESTED_SCOPES: &str =
    "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct";

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Registration {
    pub client_id: String,
    pub issuer: String,
    pub subject: String,
    pub email: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Tokens {
    pub access_token: String,
    /// Empty when the account authorized sign-in but not offline access.
    pub refresh_token: String,
    pub id_token: String,
    pub scopes: Vec<String>,
    /// Access token expiry, as seconds since the Unix epoch.
    pub expires_at: u64,
}

impl Tokens {
    pub fn allows_direct_usage(&self) -> bool {
        self.scopes.iter().any(|scope| scope == DIRECT_SCOPE)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Model {
    pub slug: String,
    pub display_name: String,
    /// The thinking levels a plan chat can run this model at.
    pub reasoning_efforts: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("Could not start the local ChatGPT sign-in listener")]
    Listener,
    #[error("ChatGPT sign-in timed out")]
    Timeout,
    #[error("ChatGPT authorization was declined")]
    Denied,
    #[error("ChatGPT returned an invalid sign-in callback")]
    Callback,
    #[error("The ChatGPT authorization code is no longer valid. Start sign-in again.")]
    CodeExpired,
    #[error("The ChatGPT session is no longer renewable. Sign in again.")]
    SessionInvalid,
    #[error("The ChatGPT client registration is invalid")]
    ClientInvalid,
    #[error("Could not verify the ChatGPT account identity")]
    Identity,
    #[error("The ChatGPT account does not match the saved registration")]
    AccountMismatch,
    #[error("ChatGPT returned an invalid credential or discovery response")]
    InvalidResponse,
    #[error("Could not reach ChatGPT. Try again shortly.")]
    Unavailable,
    #[error("ChatGPT rejected the request (HTTP {0})")]
    Rejected(u16),
}

pub struct PendingSignIn {
    authorize_url: Url,
    redirect_uri: String,
    authority: String,
    listener: TcpListener,
    expires: Instant,
    state: String,
    nonce: String,
    verifier: String,
    previous: Option<Registration>,
}

fn secret() -> Result<String, Error> {
    let mut bytes = [0; 32];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| Error::Listener)?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

pub fn begin(host_id: &str, previous: Option<Registration>) -> Result<PendingSignIn, Error> {
    begin_inner(host_id, previous, false)
}

/// Explicit opt-in after plan usage was not granted. Routine sign-in does
/// not force consent.
pub fn begin_reconsent(host_id: &str, previous: Registration) -> Result<PendingSignIn, Error> {
    begin_inner(host_id, Some(previous), true)
}

fn begin_inner(
    host_id: &str,
    previous: Option<Registration>,
    reconsent: bool,
) -> Result<PendingSignIn, Error> {
    if host_id.trim().is_empty() || host_id.len() > 255 || host_id.chars().any(char::is_control) {
        return Err(Error::ClientInvalid);
    }
    if let Some(previous) = &previous {
        validate_registration(previous)?;
    }
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|_| Error::Listener)?;
    listener
        .set_nonblocking(true)
        .map_err(|_| Error::Listener)?;
    let authority = listener
        .local_addr()
        .map_err(|_| Error::Listener)?
        .to_string();
    let redirect_uri = format!("http://{authority}{CALLBACK}");
    let state = secret()?;
    let nonce = secret()?;
    let verifier = secret()?;
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let mut authorize_url = Url::parse(AUTHORIZE).expect("valid static authorize URL");
    {
        let mut params = authorize_url.query_pairs_mut();
        let client_id = previous
            .as_ref()
            .map_or(DYNAMIC_CLIENT, |account| account.client_id.as_str());
        params
            .append_pair("client_id", client_id)
            .append_pair("ext_agent_host_id", host_id)
            .append_pair("response_type", "code")
            .append_pair("redirect_uri", &redirect_uri)
            .append_pair("scope", REQUESTED_SCOPES)
            .append_pair("resource", RESOURCE)
            .append_pair("state", &state)
            .append_pair("nonce", &nonce)
            .append_pair("code_challenge_method", "S256")
            .append_pair("code_challenge", &challenge);
        if previous.is_none() {
            params.append_pair("agent_name_hint", APP_NAME);
        }
        if reconsent {
            params.append_pair("prompt", "consent");
        }
        // Do not send ID tokens or email through browser/console URLs. The
        // ordinary OpenAI account selector handles returning sign-in.
    }
    Ok(PendingSignIn {
        authorize_url,
        redirect_uri,
        authority,
        listener,
        expires: Instant::now() + Duration::from_secs(600),
        state,
        nonce,
        verifier,
        previous,
    })
}

impl PendingSignIn {
    pub fn authorize_url(&self) -> &str {
        self.authorize_url.as_str()
    }

    pub async fn complete(self) -> Result<(Registration, Tokens), Error> {
        let previous = self.previous;
        let (result_tx, result_rx) = oneshot::channel();
        let callback = Arc::new(CallbackState {
            authority: self.authority,
            state: self.state,
            previous_client: previous.as_ref().map(|account| account.client_id.clone()),
            result_tx: Mutex::new(Some(result_tx)),
        });
        let (stop_tx, stop_rx) = oneshot::channel();
        let listener =
            tokio::net::TcpListener::from_std(self.listener).map_err(|_| Error::Listener)?;
        let app = Router::new()
            .route(CALLBACK, get(callback_handler))
            .with_state(callback);
        let server = axum::serve(listener, app)
            .with_graceful_shutdown(async {
                let _ = stop_rx.await;
            })
            .into_future();
        tokio::pin!(server);
        let code = tokio::select! {
            _ = &mut server => return Err(Error::Listener),
            result = timeout_at(self.expires, result_rx) => {
                result.map_err(|_| Error::Timeout)?.map_err(|_| Error::Listener)?
            }
        };
        let _ = stop_tx.send(());
        // Give the one accepted browser response time to leave the socket.
        let _ = timeout(Duration::from_millis(300), server).await;
        let code = code?;

        let client = http_client()?;
        let keys: Jwks = get_json(&client, jwks_url()).await?;
        let response = exchange(
            &client,
            &[
                ("grant_type", "authorization_code"),
                ("client_id", &code.client_id),
                ("code", &code.code),
                ("code_verifier", &self.verifier),
                ("redirect_uri", &self.redirect_uri),
                ("resource", RESOURCE),
            ],
            false,
        )
        .await?;
        let id_token = response.id_token.as_deref().ok_or(Error::Identity)?;
        let claims = validate_id_token(
            id_token,
            &keys,
            &code.client_id,
            Nonce::Initial(&self.nonce),
            &response.access_token,
            now()?,
        )?;
        if previous
            .as_ref()
            .is_some_and(|p| p.issuer != claims.iss || p.subject != claims.sub)
        {
            return Err(Error::AccountMismatch);
        }
        let registration = Registration {
            client_id: code.client_id,
            issuer: claims.iss,
            subject: claims.sub,
            email: claims
                .email
                .filter(|email| !email.is_empty() && !email.chars().any(char::is_control)),
        };
        Ok((registration, response.into_tokens(None)?))
    }
}

type CallbackResult = Result<Code, Error>;

struct CallbackState {
    authority: String,
    state: String,
    previous_client: Option<String>,
    result_tx: Mutex<Option<oneshot::Sender<CallbackResult>>>,
}

struct Code {
    code: String,
    client_id: String,
}

async fn callback_handler(
    State(callback): State<Arc<CallbackState>>,
    method: axum::http::Method,
    uri: Uri,
    headers: HeaderMap,
) -> Response {
    let mut hosts = headers.get_all(header::HOST).iter();
    let result = if method == axum::http::Method::GET
        && hosts.next().and_then(|host| host.to_str().ok()) == Some(callback.authority.as_str())
        && hosts.next().is_none()
    {
        parse_callback(&uri, &callback.state, callback.previous_client.as_deref())
    } else {
        None
    };
    let (status, message) = match result {
        Some(result) => {
            let message = if result.is_ok() {
                "The browser step is complete. Return to RMA to finish signing in."
            } else {
                "ChatGPT sign-in did not complete. Return to RMA."
            };
            let sent = callback
                .result_tx
                .lock()
                .ok()
                .and_then(|mut guard| guard.take())
                .is_some_and(|sender| sender.send(result).is_ok());
            if sent {
                (StatusCode::OK, message)
            } else {
                (StatusCode::GONE, "This sign-in attempt has ended.")
            }
        }
        None => (
            StatusCode::BAD_REQUEST,
            "This is not a valid RMA sign-in callback.",
        ),
    };
    let body =
        format!("<!doctype html><meta charset=utf-8><title>RMA sign-in</title><p>{message}</p>");
    let mut response = (status, Html(body)).into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response.headers_mut().insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    response.headers_mut().insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'; frame-ancestors 'none'"),
    );
    response
}

/// None means ignore the request (and keep the listener active). Once a
/// singular matching state is confirmed, a malformed OAuth result ends it.
fn parse_callback(uri: &Uri, state: &str, previous: Option<&str>) -> Option<Result<Code, Error>> {
    if uri.scheme().is_some() || uri.authority().is_some() || uri.path() != CALLBACK {
        return None;
    }
    let query = uri.query()?;
    if query.len() > 16_384 {
        return None;
    }
    let url = Url::parse(&format!("http://127.0.0.1{CALLBACK}?{query}")).ok()?;
    let mut params = HashMap::new();
    for (name, value) in url.query_pairs() {
        if params.insert(name, value).is_some() {
            return None;
        }
    }
    if params.get("state")?.as_ref() != state {
        return None;
    }
    if params.get("iss").is_some_and(|iss| iss != ISSUER) {
        return Some(Err(Error::Callback));
    }
    if let Some(error) = params.get("error") {
        return Some(Err(
            if error == "access_denied" && !params.contains_key("code") {
                Error::Denied
            } else {
                Error::Callback
            },
        ));
    }
    let result = (|| {
        let code = params
            .remove("code")
            .filter(|code| valid_secret(code))
            .ok_or(Error::Callback)?;
        let returned = params.remove("client_id");
        let client_id = match (previous, returned) {
            (Some(saved), None) => saved.to_owned(),
            (Some(saved), Some(returned)) if saved == returned => saved.to_owned(),
            (None, Some(returned)) if valid_client_id(&returned) => returned.into_owned(),
            _ => return Err(Error::Callback),
        };
        Ok(Code {
            code: code.into_owned(),
            client_id,
        })
    })();
    Some(result)
}

pub(crate) fn valid_client_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 512
        && value != DYNAMIC_CLIENT
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.' | b'~'))
}

fn validate_registration(reg: &Registration) -> Result<(), Error> {
    if reg.issuer != ISSUER || !valid_client_id(&reg.client_id) || reg.subject.trim().is_empty() {
        Err(Error::ClientInvalid)
    } else {
        Ok(())
    }
}

fn valid_secret(value: &str) -> bool {
    !value.is_empty() && value.len() <= 32_768 && value.bytes().all(|c| c.is_ascii_graphic())
}

fn http_client() -> Result<Client, Error> {
    Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|_| Error::Unavailable)
}

fn jwks_url() -> Url {
    Url::parse(JWKS).expect("valid static JWKS URL")
}

async fn get_json<T: DeserializeOwned>(client: &Client, url: Url) -> Result<T, Error> {
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|_| Error::Unavailable)?;
    let status = response.status();
    if !status.is_success() {
        return Err(status_error(status));
    }
    read_json(response).await
}

fn status_error(status: StatusCode) -> Error {
    if status.is_server_error() || status == StatusCode::TOO_MANY_REQUESTS {
        Error::Unavailable
    } else {
        Error::Rejected(status.as_u16())
    }
}

async fn read_json<T: DeserializeOwned>(mut response: reqwest::Response) -> Result<T, Error> {
    const LIMIT: usize = 1024 * 1024;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| Error::Unavailable)? {
        if bytes.len() + chunk.len() > LIMIT {
            return Err(Error::InvalidResponse);
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| Error::InvalidResponse)
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    refresh_token: Option<String>,
    id_token: Option<String>,
    token_type: String,
    expires_in: u64,
    scope: Option<String>,
}

impl TokenResponse {
    fn into_tokens(self, prior: Option<&Tokens>) -> Result<Tokens, Error> {
        if !self.token_type.eq_ignore_ascii_case("Bearer")
            || !valid_secret(&self.access_token)
            || self.expires_in == 0
        {
            return Err(Error::InvalidResponse);
        }
        let expires_at = now()?
            .checked_add(self.expires_in)
            .ok_or(Error::InvalidResponse)?;
        let scopes: Vec<String> = match self.scope {
            Some(scope) => scope.split_ascii_whitespace().map(str::to_owned).collect(),
            None => prior
                .map(|tokens| tokens.scopes.clone())
                .ok_or(Error::InvalidResponse)?,
        };
        let refresh_token = match self.refresh_token {
            Some(token) if valid_secret(&token) => token,
            None if prior.is_none() && !scopes.iter().any(|scope| scope == "offline_access") => {
                String::new()
            }
            _ => return Err(Error::InvalidResponse),
        };
        let id_token = self
            .id_token
            .or_else(|| prior.map(|tokens| tokens.id_token.clone()))
            .ok_or(Error::Identity)?;
        Ok(Tokens {
            access_token: self.access_token,
            refresh_token,
            id_token,
            scopes,
            expires_at,
        })
    }
}

fn now() -> Result<u64, Error> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .map_err(|_| Error::InvalidResponse)
}

#[derive(Deserialize)]
#[serde(untagged)]
enum OAuthCode {
    Flat(String),
    Nested { code: String },
}

#[derive(Deserialize)]
struct OAuthError {
    error: OAuthCode,
}

async fn exchange(
    client: &Client,
    params: &[(&str, &str)],
    refreshing: bool,
) -> Result<TokenResponse, Error> {
    let response = client
        .post(TOKEN)
        .form(params)
        .send()
        .await
        .map_err(|_| Error::Unavailable)?;
    let status = response.status();
    if status == StatusCode::OK {
        return read_json(response).await;
    }
    let oauth_error = if status.is_client_error() && status != StatusCode::TOO_MANY_REQUESTS {
        read_json::<OAuthError>(response).await.ok()
    } else {
        None
    };
    let code = oauth_error.map(|error| match error.error {
        OAuthCode::Flat(code) | OAuthCode::Nested { code } => code,
    });
    match code.as_deref() {
        Some("invalid_client") => Err(Error::ClientInvalid),
        Some("invalid_grant") if !refreshing => Err(Error::CodeExpired),
        Some(
            "invalid_grant"
            | "invalid_refresh_token"
            | "token_expired"
            | "refresh_token_expired"
            | "refresh_token_invalidated"
            | "refresh_token_reused",
        ) if refreshing => Err(Error::SessionInvalid),
        _ => Err(status_error(status)),
    }
}

#[derive(Deserialize)]
struct Jwks {
    keys: Vec<Jwk>,
}

#[derive(Deserialize)]
struct Jwk {
    kty: String,
    kid: Option<String>,
    alg: Option<String>,
    #[serde(rename = "use")]
    purpose: Option<String>,
    key_ops: Option<Vec<String>>,
    n: Option<String>,
    e: Option<String>,
}

#[derive(Deserialize)]
struct JwtHeader {
    alg: String,
    kid: String,
    crit: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Audience {
    One(String),
    Many(Vec<String>),
}

#[derive(Deserialize)]
struct IdClaims {
    iss: String,
    sub: String,
    aud: Audience,
    azp: Option<String>,
    exp: u64,
    iat: u64,
    nbf: Option<u64>,
    nonce: Option<String>,
    email: Option<String>,
    at_hash: Option<String>,
}

enum Nonce<'a> {
    Initial(&'a str),
    Refresh(Option<String>),
}

fn decode_url(value: &str) -> Result<Vec<u8>, Error> {
    URL_SAFE_NO_PAD.decode(value).map_err(|_| Error::Identity)
}

fn decode_json<T: DeserializeOwned>(value: &str) -> Result<T, Error> {
    serde_json::from_slice(&decode_url(value)?).map_err(|_| Error::Identity)
}

fn split_jwt(jwt: &str) -> Result<(&str, &str, &str, &str), Error> {
    if jwt.len() > 32_768 {
        return Err(Error::Identity);
    }
    let (signed, signature) = jwt.rsplit_once('.').ok_or(Error::Identity)?;
    let (head, payload) = signed.split_once('.').ok_or(Error::Identity)?;
    Ok((signed, head, payload, signature))
}

fn validate_id_token(
    jwt: &str,
    keys: &Jwks,
    audience: &str,
    nonce: Nonce<'_>,
    access_token: &str,
    now: u64,
) -> Result<IdClaims, Error> {
    let (signed, head, payload, signature) = split_jwt(jwt)?;
    let header: JwtHeader = decode_json(head)?;
    // OpenAI's published discovery currently supports only RS256.
    if header.alg != "RS256"
        || header.kid.is_empty()
        || header.crit.is_some_and(|crit| !crit.is_empty())
    {
        return Err(Error::Identity);
    }
    let mut matching = keys
        .keys
        .iter()
        .filter(|key| key.kid.as_deref() == Some(&header.kid));
    let key = matching.next().ok_or(Error::Identity)?;
    if matching.next().is_some()
        || key.kty != "RSA"
        || key.alg.as_deref().is_some_and(|alg| alg != "RS256")
        || key
            .purpose
            .as_deref()
            .is_some_and(|purpose| purpose != "sig")
        || key
            .key_ops
            .as_ref()
            .is_some_and(|ops| !ops.iter().any(|op| op == "verify"))
    {
        return Err(Error::Identity);
    }
    RsaPublicKeyComponents {
        n: decode_url(key.n.as_deref().ok_or(Error::Identity)?)?,
        e: decode_url(key.e.as_deref().ok_or(Error::Identity)?)?,
    }
    .verify(
        &RSA_PKCS1_2048_8192_SHA256,
        signed.as_bytes(),
        &decode_url(signature)?,
    )
    .map_err(|_| Error::Identity)?;

    let claims: IdClaims = decode_json(payload)?;
    validate_claims(&claims, audience, nonce, access_token, now)?;
    Ok(claims)
}

/// Who signed in just now, as issuer and subject. The ID token must be from
/// OpenAI, for this client, this attempt and this access token.
pub(crate) async fn verified_subject(
    id_token: &str,
    client_id: &str,
    nonce: &str,
    access_token: &str,
) -> Result<(String, String), Error> {
    let keys: Jwks = get_json(&http_client()?, jwks_url()).await?;
    let claims = validate_id_token(
        id_token,
        &keys,
        client_id,
        Nonce::Initial(nonce),
        access_token,
        now()?,
    )?;
    Ok((claims.iss, claims.sub))
}

fn validate_claims(
    claims: &IdClaims,
    audience: &str,
    nonce: Nonce<'_>,
    access_token: &str,
    now: u64,
) -> Result<(), Error> {
    let audience_ok = match &claims.aud {
        Audience::One(aud) => aud == audience,
        Audience::Many(aud) => {
            aud.iter().any(|aud| aud == audience)
                && (aud.len() == 1 || claims.azp.as_deref() == Some(audience))
        }
    };
    let nonce_ok = match nonce {
        Nonce::Initial(expected) => claims.nonce.as_deref() == Some(expected),
        Nonce::Refresh(original) => claims.nonce.is_none() || claims.nonce == original,
    };
    let hash_ok = claims.at_hash.as_ref().is_none_or(|hash| {
        let digest = Sha256::digest(access_token.as_bytes());
        hash == &URL_SAFE_NO_PAD.encode(&digest[..16])
    });
    if claims.iss != ISSUER
        || claims.sub.trim().is_empty()
        || claims.sub.chars().any(char::is_control)
        || !audience_ok
        || claims.azp.as_deref().is_some_and(|azp| azp != audience)
        || claims.exp <= now
        || claims.iat > now.saturating_add(60)
        || claims.nbf.is_some_and(|nbf| nbf > now.saturating_add(60))
        || !nonce_ok
        || !hash_ok
    {
        return Err(Error::Identity);
    }
    Ok(())
}

pub async fn refresh(registration: &Registration, tokens: &Tokens) -> Result<Tokens, Error> {
    validate_registration(registration)?;
    if !valid_secret(&tokens.refresh_token) {
        return Err(Error::SessionInvalid);
    }
    let client = http_client()?;
    // Fetch keys before a potentially rotating exchange, so a JWKS outage
    // cannot consume the existing refresh token.
    let keys: Jwks = get_json(&client, jwks_url()).await?;
    let response = exchange(
        &client,
        &[
            ("grant_type", "refresh_token"),
            ("client_id", &registration.client_id),
            ("refresh_token", &tokens.refresh_token),
            ("resource", RESOURCE),
        ],
        true,
    )
    .await?;
    if let Some(id_token) = &response.id_token {
        // The old ID token came from our protected, validated account record.
        // A refresh ID token ordinarily omits nonce; if present it must match.
        let (_, _, payload, _) = split_jwt(&tokens.id_token)?;
        let original: IdClaims = decode_json(payload)?;
        let claims = validate_id_token(
            id_token,
            &keys,
            &registration.client_id,
            Nonce::Refresh(original.nonce),
            &response.access_token,
            now()?,
        )?;
        if claims.sub != registration.subject {
            return Err(Error::AccountMismatch);
        }
    }
    response.into_tokens(Some(tokens))
}

#[derive(Deserialize)]
struct Discovery {
    issuer: String,
    revocation_endpoint: String,
}

fn revocation_url(discovery: Discovery) -> Result<Url, Error> {
    let url = Url::parse(&discovery.revocation_endpoint).map_err(|_| Error::InvalidResponse)?;
    let issuer = Url::parse(ISSUER).expect("valid static issuer URL");
    if discovery.issuer != ISSUER
        || url.origin() != issuer.origin()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(Error::InvalidResponse);
    }
    Ok(url)
}

pub async fn revoke(registration: &Registration, refresh_token: &str) -> Result<(), Error> {
    validate_registration(registration)?;
    if !valid_secret(refresh_token) {
        return Err(Error::SessionInvalid);
    }
    let client = http_client()?;
    for retry in 0..3 {
        match revoke_once(&client, &registration.client_id, refresh_token).await {
            Err(Error::Unavailable) => {
                if retry < 2 {
                    tokio::time::sleep(Duration::from_millis(250 << retry)).await;
                }
            }
            result => return result,
        }
    }
    Err(Error::Unavailable)
}

async fn revoke_once(client: &Client, client_id: &str, refresh_token: &str) -> Result<(), Error> {
    let discovery = get_json(
        client,
        Url::parse(DISCOVERY).expect("valid static discovery URL"),
    )
    .await?;
    let response = client
        .post(revocation_url(discovery)?)
        .form(&[
            ("token", refresh_token),
            ("token_type_hint", "refresh_token"),
            ("client_id", client_id),
        ])
        .send()
        .await
        .map_err(|_| Error::Unavailable)?;
    let status = response.status();
    if status == StatusCode::OK {
        Ok(())
    } else {
        Err(status_error(status))
    }
}

#[derive(Deserialize)]
struct Catalog {
    models: Vec<CatalogModel>,
}

#[derive(Deserialize)]
struct CatalogModel {
    slug: String,
    display_name: String,
    visibility: String,
    supported_in_api: Option<bool>,
    supported_reasoning_levels: Option<Vec<ReasoningLevel>>,
}

#[derive(Deserialize)]
struct ReasoningLevel {
    effort: String,
}

/// Levels that need Codex's own agents, which a plan chat runs without. Codex
/// takes them there and quietly runs a lower level, or none at all.
const AGENT_LEVELS: &[&str] = &["ultra", "persistent"];

/// The models a chat can pick, as Codex lists them for its own sign-in: the
/// ones OpenAI hides from its short list are here too, after the others, so
/// the first model is always one it recommends.
fn pickable(catalog: Catalog) -> Vec<Model> {
    let (listed, hidden): (Vec<_>, Vec<_>) = catalog
        .models
        .into_iter()
        .filter(|entry| {
            matches!(entry.visibility.as_str(), "list" | "hide")
                && entry.supported_in_api != Some(false)
                && !entry.slug.trim().is_empty()
                && !entry.display_name.trim().is_empty()
        })
        .partition(|entry| entry.visibility == "list");
    if listed.is_empty() {
        return Vec::new();
    }
    listed
        .into_iter()
        .chain(hidden)
        .map(|entry| Model {
            slug: entry.slug,
            display_name: entry.display_name,
            reasoning_efforts: entry
                .supported_reasoning_levels
                .unwrap_or_default()
                .into_iter()
                .map(|level| level.effort)
                .filter(|effort| {
                    !effort.trim().is_empty() && !AGENT_LEVELS.contains(&effort.as_str())
                })
                .collect(),
        })
        .collect()
}

pub async fn models(access_token: &str) -> Result<Vec<Model>, Error> {
    if !valid_secret(access_token) {
        return Err(Error::SessionInvalid);
    }
    let response = http_client()?
        .get(MODELS)
        .bearer_auth(access_token)
        .send()
        .await
        .map_err(|_| Error::Unavailable)?;
    let status = response.status();
    if status != StatusCode::OK {
        return Err(status_error(status));
    }
    Ok(pickable(read_json(response).await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLIENT: &str = "oaiapp_test";

    fn account() -> Registration {
        Registration {
            client_id: CLIENT.to_owned(),
            issuer: ISSUER.to_owned(),
            subject: "two-distinct-registrations-can-share-this-subject".to_owned(),
            email: Some("test@example.invalid".to_owned()),
        }
    }

    fn models_in(catalog: serde_json::Value) -> Vec<Model> {
        pickable(serde_json::from_value(catalog).unwrap())
    }

    #[test]
    fn a_plan_offers_hidden_models_last_and_each_ones_own_levels() {
        let models = models_in(serde_json::json!({"models": [
            {"slug": "reserve", "display_name": "Reserve", "visibility": "hide",
             "supported_in_api": true, "supported_reasoning_levels": [{"effort": "high"}]},
            {"slug": "astra", "display_name": "Astra", "visibility": "list",
             "supported_in_api": true, "supported_reasoning_levels": [
                {"effort": "low", "description": "Quick"}, {"effort": "max"},
                {"effort": "ultra"}, {"effort": "persistent"}]},
            {"slug": "plain", "display_name": "Plain", "visibility": "list"},
            {"slug": "app-only", "display_name": "App only", "visibility": "list",
             "supported_in_api": false},
            {"slug": "gone", "display_name": "Gone", "visibility": "none"},
        ]}));
        let rows: Vec<_> = models
            .iter()
            .map(|model| (model.slug.as_str(), model.reasoning_efforts.join(",")))
            .collect();
        assert_eq!(
            rows,
            [
                ("astra", "low,max".to_owned()),
                ("plain", String::new()),
                ("reserve", "high".to_owned()),
            ]
        );
    }

    #[test]
    fn hidden_models_alone_are_no_list() {
        let models = models_in(serde_json::json!({"models": [
            {"slug": "reserve", "display_name": "Reserve", "visibility": "hide"},
        ]}));
        assert!(models.is_empty());
    }

    #[test]
    fn authorize_uses_exact_loopback_and_fresh_pkce() {
        let pending = begin("urn:uuid:example", None).unwrap();
        let params = pending
            .authorize_url
            .query_pairs()
            .collect::<HashMap<_, _>>();
        assert_eq!(params["redirect_uri"], pending.redirect_uri);
        assert_eq!(
            pending.redirect_uri,
            format!(
                "http://127.0.0.1:{}{CALLBACK}",
                pending.listener.local_addr().unwrap().port()
            )
        );
        assert_eq!(params["client_id"], DYNAMIC_CLIENT);
        assert_eq!(params["agent_name_hint"], APP_NAME);
        assert_eq!(params["ext_agent_host_id"], "urn:uuid:example");
        assert_eq!(params["nonce"], pending.nonce);
        assert_eq!(params["state"], pending.state);
        assert_eq!(params["scope"], REQUESTED_SCOPES);
        assert_eq!(params["resource"], RESOURCE);
        assert_eq!(params["code_challenge_method"], "S256");
        assert_eq!(
            params["code_challenge"],
            URL_SAFE_NO_PAD.encode(Sha256::digest(pending.verifier.as_bytes()))
        );
        assert!(!params.values().any(|v| v == &pending.verifier));
        let returning = begin("urn:uuid:example", Some(account())).unwrap();
        assert_ne!(pending.state, returning.state);
        assert_ne!(pending.nonce, returning.nonce);
        assert_ne!(pending.verifier, returning.verifier);
        let params = returning
            .authorize_url
            .query_pairs()
            .collect::<HashMap<_, _>>();
        assert_eq!(params["client_id"], CLIENT);
        for omitted in ["agent_name_hint", "id_token_hint", "login_hint", "prompt"] {
            assert!(!params.contains_key(omitted));
        }
        assert!(
            begin_reconsent("urn:uuid:example", account())
                .unwrap()
                .authorize_url
                .query_pairs()
                .any(|(key, value)| key == "prompt" && value == "consent")
        );
    }

    #[test]
    fn callback_validates_state_issuer_and_registration() {
        let callback = |query: &str, previous| {
            let uri = format!("{CALLBACK}?{query}").parse().unwrap();
            parse_callback(&uri, "matching", previous)
        };
        assert!(callback("state=wrong&code=a", None).is_none());
        assert!(callback("state=matching&%73tate=matching&code=a", None).is_none());
        assert!(callback("state=matching&code=a&code=b&client_id=oaiapp_a", None).is_none());
        assert!(matches!(
            callback("state=matching&error=access_denied", None),
            Some(Err(Error::Denied))
        ));
        assert!(matches!(
            callback("state=matching&error=access_denied&code=a", None),
            Some(Err(Error::Callback))
        ));
        assert!(matches!(
            callback(
                "state=matching&code=a&iss=https://other.example",
                Some(CLIENT)
            ),
            Some(Err(Error::Callback))
        ));
        assert!(matches!(
            callback("state=matching&code=a&client_id=oaiapp_other", Some(CLIENT)),
            Some(Err(Error::Callback))
        ));
        assert!(matches!(
            callback("state=matching&code=a&client_id=dynamic_agent_client", None),
            Some(Err(Error::Callback))
        ));
        assert!(matches!(
            callback("state=matching&code=a", None),
            Some(Err(Error::Callback))
        ));
        assert_eq!(
            callback("state=matching&code=a", Some(CLIENT))
                .unwrap()
                .unwrap()
                .client_id,
            CLIENT
        );
        assert_eq!(
            callback("state=matching&code=a&client_id=oaiapp_new", None)
                .unwrap()
                .unwrap()
                .client_id,
            "oaiapp_new"
        );
    }

    #[tokio::test]
    async fn loopback_rejects_unrelated_requests_and_completes_denial_without_network() {
        let pending = begin("urn:uuid:example", None).unwrap();
        let authority = pending.authority.clone();
        let redirect = pending.redirect_uri.clone();
        let state = pending.state.clone();
        let completed = tokio::spawn(pending.complete());
        let browser = Client::builder().no_proxy().build().unwrap();
        let wrong_host = browser
            .get(format!("{redirect}?state={state}&error=access_denied"))
            .header(header::HOST, "other.example")
            .send()
            .await
            .unwrap();
        assert_eq!(wrong_host.status(), StatusCode::BAD_REQUEST);
        let unrelated = browser
            .get(format!(
                "http://{authority}/callback?state={state}&error=access_denied"
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(unrelated.status(), StatusCode::NOT_FOUND);
        let wrong_state = browser
            .get(format!("{redirect}?state=wrong&error=access_denied"))
            .send()
            .await
            .unwrap();
        assert_eq!(wrong_state.status(), StatusCode::BAD_REQUEST);
        let denied = browser
            .get(format!(
                "{redirect}?state={state}&error=access_denied&error_description=private"
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(denied.status(), StatusCode::OK);
        assert_eq!(denied.headers()[header::CACHE_CONTROL], "no-store");
        assert_eq!(denied.headers()[header::REFERRER_POLICY], "no-referrer");
        assert!(!denied.text().await.unwrap().contains("private"));
        assert!(matches!(completed.await.unwrap(), Err(Error::Denied)));
    }

    #[test]
    fn identity_only_is_preserved_and_refresh_replaces_the_grant() {
        let synthetic = |scope, refresh_token, id_token| TokenResponse {
            access_token: "opaque-access".to_owned(),
            refresh_token,
            id_token,
            token_type: "Bearer".to_owned(),
            expires_in: 3600,
            scope,
        };
        let identity = synthetic(
            Some("openid email".to_owned()),
            None,
            Some("signed-id".to_owned()),
        )
        .into_tokens(None)
        .unwrap();
        assert!(!identity.allows_direct_usage());
        assert!(identity.refresh_token.is_empty());
        let direct = synthetic(
            Some(REQUESTED_SCOPES.to_owned()),
            Some("refresh1".to_owned()),
            Some("signed-id".to_owned()),
        )
        .into_tokens(None)
        .unwrap();
        assert!(direct.allows_direct_usage());
        let refreshed = synthetic(
            Some("openid offline_access".to_owned()),
            Some("refresh2".to_owned()),
            None,
        )
        .into_tokens(Some(&direct))
        .unwrap();
        assert!(!refreshed.allows_direct_usage());
        assert_eq!(refreshed.refresh_token, "refresh2");
        assert_eq!(refreshed.id_token, "signed-id");
        assert!(matches!(
            synthetic(None, None, None).into_tokens(Some(&direct)),
            Err(Error::InvalidResponse)
        ));
    }

    #[test]
    fn discovery_never_redirects_revocation_secrets_to_another_origin() {
        for endpoint in [
            "https://auth.openai.com.example.test/revoke",
            "https://auth.openai.com:1234/revoke",
            "https://user@auth.openai.com/revoke",
            "http://auth.openai.com/revoke",
            "https://auth.openai.com/revoke?redirect=https://example.test",
        ] {
            assert_eq!(
                revocation_url(Discovery {
                    issuer: ISSUER.to_owned(),
                    revocation_endpoint: endpoint.to_owned(),
                }),
                Err(Error::InvalidResponse)
            );
        }
        let endpoint = "https://auth.openai.com/api/accounts/oauth/revoke";
        assert_eq!(
            revocation_url(Discovery {
                issuer: ISSUER.to_owned(),
                revocation_endpoint: endpoint.to_owned(),
            })
            .unwrap()
            .as_str(),
            endpoint
        );
    }
}

#[cfg(test)]
mod signature_tests {
    use super::*;

    // Generated from a disposable RSA test key; only its public component and
    // one signed, synthetic ID token are retained. No provider credentials.
    const KEYS: &str = r#"{"keys":[{"kty":"RSA","n":"qi1VSa_sugix-0el1I318_Qibm3cJCcqOcfku3ghzEDhymQACe8MWysFcdAco2iMKGzG6o9qOXzDGquPrAILFWNaB8WS-9Rf1GZsFs9QQd1UtsCAwxGUD9boFdZvg9GuKxw0dpmfZoJ7ixohmA7E4Ug1-rzlUHTTDuaOfylYtS-M9Ed3Pm5ahQbDH1utB2o9ddQPemhjUnGpuqjeRFO1RLOEtLEjJA8gOh7PKig_Nd0y-E-4Aixvw6j_aDadnbHF5_dNGjSAQj0HW2OpUFCuG45MQitYTmznNpSjQ103PigoOkcjjTa57eq5_BfVX6jIZVbsa-8e2_DHMVJq-bzIiQ","e":"AQAB","kid":"test","use":"sig","alg":"RS256"}]}"#;
    const JWT: &str = "eyJhbGciOiJSUzI1NiIsImtpZCI6InRlc3QifQ.eyJpc3MiOiJodHRwczovL2F1dGgub3BlbmFpLmNvbSIsInN1YiI6InN1YmplY3QiLCJhdWQiOiJvYWlhcHBfdGVzdCIsIm5vbmNlIjoibm9uY2UiLCJpYXQiOjEwMDAsImV4cCI6MjAwMCwiZW1haWwiOiJuYW1lQGV4YW1wbGUuaW52YWxpZCJ9.SkFmGnW_Lpbk8bMwm-ew6UjKChFJw6BJZu29Mhh_MHj4jc7yh7nKeEfkSi9GE0fMJibTHmgyGP4Q-yXawl6KXCy5LltImE2Md60Ms5TzWYhDXotYznhzwDKi060H32h0DH5DKV3K9cNnDjLvWkqBblhBAViwK8-qz2QbEU9GpBF4E1FeyD8hEVyL75y13iPf5LXwLlHglL42yQxr_d5-URgYEnuydBVAq6uAfUIglxg-clFz8udD7329vpyEFZi1HWv1r-y3_hcqOiQLhlwhjuv-nt8Icmp_m8-SNyyBzI_688lYtRY5zORhY0lnMI8C84i_OX7U48bcYoE8WD2QJg";

    #[test]
    fn signed_id_token_requires_authentic_claims_for_this_attempt() {
        let keys = serde_json::from_str(KEYS).unwrap();
        let valid = validate_id_token(
            JWT,
            &keys,
            "oaiapp_test",
            Nonce::Initial("nonce"),
            "access",
            1500,
        )
        .unwrap();
        assert_eq!(valid.sub, "subject");
        assert_eq!(valid.email.as_deref(), Some("name@example.invalid"));
        let verify = |jwt: &str, audience, nonce, now| {
            validate_id_token(jwt, &keys, audience, Nonce::Initial(nonce), "access", now)
        };
        assert!(matches!(
            verify(JWT, "other-client", "nonce", 1500),
            Err(Error::Identity)
        ));
        assert!(matches!(
            verify(JWT, "oaiapp_test", "other-nonce", 1500),
            Err(Error::Identity)
        ));
        assert!(matches!(
            verify(JWT, "oaiapp_test", "nonce", 2000),
            Err(Error::Identity)
        ));
        let (_, head, payload, signature) = split_jwt(JWT).unwrap();
        let mut forged: serde_json::Value = decode_json(payload).unwrap();
        forged["sub"] = "another-user".into();
        let forged = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&forged).unwrap());
        let forged_jwt = format!("{head}.{forged}.{signature}");
        assert!(matches!(
            verify(&forged_jwt, "oaiapp_test", "nonce", 1500),
            Err(Error::Identity)
        ));
        let mut wrong_issuer = valid;
        wrong_issuer.iss = "https://not-openai.invalid".to_owned();
        assert_eq!(
            validate_claims(
                &wrong_issuer,
                "oaiapp_test",
                Nonce::Initial("nonce"),
                "access",
                1500
            ),
            Err(Error::Identity)
        );
    }
}

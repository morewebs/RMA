//! Where Cloud mode reaches moreweb. Production by default; the environment
//! points a daemon at a local backend or the test double.

#[derive(Clone, Debug)]
pub struct CloudConfig {
    /// The registry, e.g. `https://api.moreweb.space/v1/openremote`.
    pub api_base: String,
    /// The OAuth issuer, e.g. `https://auth.moreweb.space/v1/auth`.
    pub auth_issuer: String,
    pub client_id: String,
    /// This device's name in the user's device list.
    pub device_name: String,
    /// The OS this device registers as (`windows`, `linux`, `android`...).
    pub platform: String,
    /// Where the sign-in page sends the browser back. None is the loopback
    /// callback on this daemon's own port; the Android app, which the OS
    /// may freeze while the browser is in front, takes [`APP_REDIRECT`].
    pub redirect_uri: Option<String>,
}

pub const DEFAULT_API: &str = "https://api.moreweb.space/v1/openremote";
pub const DEFAULT_ISSUER: &str = "https://auth.moreweb.space/v1/auth";
pub const CLIENT_ID: &str = "openremote-desktop";
/// The Android app's sign-in return address: a private-use scheme named
/// after the app's id (RFC 8252 7.1), which the OS hands to the app.
pub const APP_REDIRECT: &str = "space.moreweb.openremote:/cloud/callback";

/// Return the query of a native sign-in callback. Apple URL delivery can
/// serialize a hostless URL with an explicit empty authority (three slashes).
/// The registered redirect URI is unchanged; no host or other path is allowed.
pub fn app_redirect_query(url: &str) -> Option<&str> {
    let (target, query) = url.split_once('?')?;
    let (scheme, path) = target.split_once(':')?;
    let (expected_scheme, expected_path) = APP_REDIRECT.split_once(':')?;
    (scheme.eq_ignore_ascii_case(expected_scheme)
        && (path == expected_path || path.strip_prefix("//") == Some(expected_path))
        && !query.is_empty()
        && !query.contains('#'))
    .then_some(query)
}

/// A phone drives machines and is never one: it can't run harnesses.
pub fn is_phone(platform: &str) -> bool {
    matches!(platform, "android" | "ios")
}

impl CloudConfig {
    /// `OPENREMOTE_CLOUD_API`, `OPENREMOTE_AUTH_ISSUER` and
    /// `OPENREMOTE_DEVICE_NAME` override the defaults.
    pub fn from_env() -> Self {
        let var = |name: &str| std::env::var(name).ok().filter(|v| !v.trim().is_empty());
        Self {
            api_base: var("OPENREMOTE_CLOUD_API")
                .unwrap_or_else(|| DEFAULT_API.to_string())
                .trim_end_matches('/')
                .to_string(),
            auth_issuer: var("OPENREMOTE_AUTH_ISSUER")
                .unwrap_or_else(|| DEFAULT_ISSUER.to_string())
                .trim_end_matches('/')
                .to_string(),
            client_id: CLIENT_ID.to_string(),
            device_name: var("OPENREMOTE_DEVICE_NAME").unwrap_or_else(openremote_core::hostname),
            platform: std::env::consts::OS.to_string(),
            redirect_uri: None,
        }
    }

    /// The relay's WebSocket URL, derived from the registry's.
    pub fn relay_url(&self) -> String {
        let base = if let Some(rest) = self.api_base.strip_prefix("https://") {
            format!("wss://{rest}")
        } else if let Some(rest) = self.api_base.strip_prefix("http://") {
            format!("ws://{rest}")
        } else {
            self.api_base.clone()
        };
        format!("{base}/relay")
    }
}

#[cfg(test)]
mod tests {
    use super::app_redirect_query;

    #[test]
    fn app_callback_accepts_only_the_registered_scheme_and_hostless_path() {
        let query = "code=an%2Bexample&state=test";
        for target in [
            "space.moreweb.openremote:/cloud/callback",
            "space.moreweb.openremote:///cloud/callback",
            "SPACE.MOREWEB.OPENREMOTE:/cloud/callback",
        ] {
            assert_eq!(
                app_redirect_query(&format!("{target}?{query}")),
                Some(query)
            );
        }
        for url in [
            "space.moreweb.openremote://cloud/callback?code=x",
            "space.moreweb.openremote://example.test/cloud/callback?code=x",
            "space.moreweb.openremote:/other?code=x",
            "https://example.test/cloud/callback?code=x",
            "space.moreweb.openremote:/cloud/callback?",
            "space.moreweb.openremote:/cloud/callback?code=x#fragment",
        ] {
            assert_eq!(app_redirect_query(url), None);
        }
    }
}

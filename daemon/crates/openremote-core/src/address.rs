//! The address of a model server: read from whatever a person pasted, and
//! joined to every request path here and nowhere else.
//!
//! Servers put their OpenAI-style API under `/v1`, at the root, or behind a
//! path of their own, and people paste any of these with or without a scheme,
//! or a whole request address from an example. [`candidates`] turns that into
//! the forms worth trying, most likely first.
//!
//! No error repeats the address: it may hold a password.

use std::net::{Ipv4Addr, Ipv6Addr};

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum AddressError {
    #[error("Enter the address of the server.")]
    Empty,
    #[error("Put the key in the key field, not in the address.")]
    Credentials,
    #[error("Use an http or https address.")]
    Protocol,
    #[error("That doesn't look like a server address.")]
    Invalid,
}

/// What an OpenAI-style client calls the base address: scheme, host and path,
/// with no slash at the end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApiRoot {
    base: String,
}

/// The ends of full request addresses, as people copy them from examples.
const REQUEST_PATHS: [&[&str]; 11] = [
    &["chat", "completions"],
    &["messages", "count_tokens"],
    &["audio", "transcriptions"],
    &["audio", "translations"],
    &["audio", "speech"],
    &["api", "tags"],
    &["completions"],
    &["embeddings"],
    &["messages"],
    &["models"],
    &["responses"],
];

const LONGEST: usize = 2083;

/// The addresses to try, most likely first. There is always at least one.
///
/// Without a scheme, this computer and private networks get `http` first and
/// anything else gets only `https`, so a key never goes to a public address
/// over plain `http` unless the user typed it.
pub fn candidates(raw: &str) -> Result<Vec<ApiRoot>, AddressError> {
    let typed = Typed::read(raw)?;
    let mut roots: Vec<ApiRoot> = Vec::new();
    for scheme in typed.schemes() {
        let bare = typed.base(scheme);
        let last = typed.path.last().map(String::as_str).unwrap_or_default();
        let versioned = with_v1(&bare);
        let order = if last == "v1" {
            vec![bare.clone(), strip_v1(&bare).to_string()]
        } else if is_version(last) {
            vec![bare]
        } else if typed.path.iter().any(|segment| is_version(segment)) {
            vec![bare, versioned]
        } else {
            vec![versioned, bare]
        };
        for base in order {
            let root = ApiRoot { base };
            if !roots.contains(&root) {
                roots.push(root);
            }
        }
    }
    Ok(roots)
}

/// An address as RMA stores it when nobody has checked it: cleaned, with no
/// guess about `/v1` written into it.
pub fn clean(raw: &str) -> Result<String, AddressError> {
    let typed = Typed::read(raw)?;
    Ok(typed.base(typed.schemes()[0]))
}

/// The server's model list. `path` is the user's own place for it: a full
/// address, or a path below the address they typed.
pub fn models_url(saved: &str, path: Option<&str>) -> Result<String, AddressError> {
    let Some(path) = path.map(str::trim).filter(|path| !path.is_empty()) else {
        return Ok(ApiRoot::saved(saved)?.url("models"));
    };
    if path.starts_with("http://") || path.starts_with("https://") {
        return listing_address(path);
    }
    Ok(format!("{}/{}", clean(saved)?, path.trim_matches('/')))
}

/// A full address of a model list, kept whole: unlike a server's address, its
/// last part is wanted.
pub fn listing_address(raw: &str) -> Result<String, AddressError> {
    let typed = Typed::split(raw)?;
    Ok(typed.base(typed.schemes()[0]))
}

impl ApiRoot {
    /// Reads an address RMA saved. One that ends in a slash was found to have
    /// no `/v1` (see [`ApiRoot::to_saved`]); any other is cleaned as typed.
    pub fn saved(saved: &str) -> Result<Self, AddressError> {
        if saved.ends_with('/') {
            return Ok(Self {
                base: clean(saved)?,
            });
        }
        // `candidates` is never empty.
        candidates(saved)?
            .into_iter()
            .next()
            .ok_or(AddressError::Invalid)
    }

    /// The form to store: [`ApiRoot::saved`] reads the same root back.
    pub fn to_saved(&self) -> String {
        match Self::saved(&self.base) {
            Ok(root) if root == *self => self.base.clone(),
            _ => format!("{}/", self.base),
        }
    }

    /// The full address for one request path, such as `models`,
    /// `chat/completions`, `responses`, `messages` or `audio/speech`.
    pub fn url(&self, path: &str) -> String {
        let path = path.trim_matches('/');
        if path == "messages" {
            // Claude Code adds /v1/messages to the form without /v1, whatever
            // comes before it, so a check must ask in the same place.
            return format!("{}/v1/messages", self.without_v1());
        }
        format!("{}/{path}", self.base)
    }

    /// For Apps that add `/chat/completions` or `/responses` themselves. It
    /// ends in `/v1` unless the server keeps its API somewhere else.
    pub fn with_v1(&self) -> String {
        self.base.clone()
    }

    /// For Claude Code, which adds `/v1/messages` itself.
    pub fn without_v1(&self) -> String {
        strip_v1(&self.base).to_string()
    }

    /// Scheme, host and port. Two roots with the same origin reach the same
    /// program.
    pub fn origin(&self) -> &str {
        let host = self.base.find("://").map_or(0, |at| at + 3);
        let end = self.base[host..]
            .find('/')
            .map_or(self.base.len(), |at| host + at);
        &self.base[..end]
    }

    pub fn host(&self) -> &str {
        let origin = self.origin();
        origin.split_once("://").map_or(origin, |(_, host)| host)
    }

    pub fn is_https(&self) -> bool {
        self.base.starts_with("https://")
    }
}

fn with_v1(base: &str) -> String {
    format!("{base}/v1")
}

fn strip_v1(base: &str) -> &str {
    base.strip_suffix("/v1").unwrap_or(base)
}

/// `v1`, `v4`, `v1beta`, `v1.0`.
fn is_version(segment: &str) -> bool {
    let Some(rest) = segment.strip_prefix(['v', 'V']) else {
        return false;
    };
    let rest = rest.to_ascii_lowercase();
    let number = rest.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.');
    if number.len() == rest.len() || rest.starts_with('.') {
        return false;
    }
    ["", "alpha", "beta"].into_iter().any(|stage| {
        number
            .strip_prefix(stage)
            .is_some_and(|tail| tail.chars().all(|c| c.is_ascii_digit()))
    })
}

struct Typed {
    /// None when the user typed none.
    scheme: Option<&'static str>,
    host: String,
    port: Option<u16>,
    private: bool,
    path: Vec<String>,
}

impl Typed {
    /// The server's address, without the request path it may have come with.
    fn read(raw: &str) -> Result<Self, AddressError> {
        let mut typed = Self::split(raw)?;
        for segment in &mut typed.path {
            if is_version(segment) {
                segment.make_ascii_lowercase();
            }
        }
        let request = REQUEST_PATHS.iter().find(|words| {
            typed.path.len() >= words.len()
                && typed.path[typed.path.len() - words.len()..]
                    .iter()
                    .zip(**words)
                    .all(|(segment, word)| segment.eq_ignore_ascii_case(word))
        });
        if let Some(words) = request {
            typed.path.truncate(typed.path.len() - words.len());
        }
        while matches!(typed.path.as_slice(), [.., a, b] if a == "v1" && b == "v1") {
            typed.path.pop();
        }
        Ok(typed)
    }

    fn split(raw: &str) -> Result<Self, AddressError> {
        let quotes =
            |c: char| c.is_whitespace() || "\"'`<>\u{201c}\u{201d}\u{2018}\u{2019}".contains(c);
        let text = raw
            .trim_matches(quotes)
            .trim_end_matches([',', ';'])
            .trim_matches(quotes)
            .replace('\\', "/");
        if text.is_empty() {
            return Err(AddressError::Empty);
        }
        if text.len() > LONGEST || text.chars().any(|c| c.is_control() || c.is_whitespace()) {
            return Err(AddressError::Invalid);
        }
        let (scheme, rest) = split_scheme(&text)?;
        let rest = rest.trim_start_matches('/');
        let rest = &rest[..rest.find(['?', '#']).unwrap_or(rest.len())];
        let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
        if authority.contains('@') {
            return Err(AddressError::Credentials);
        }
        let (host, port) = split_port(authority)?;
        let (host, private) = read_host(&host)?;
        let mut segments = Vec::new();
        for segment in path.split('/') {
            match segment {
                "" | "." => {}
                ".." => return Err(AddressError::Invalid),
                _ if !segment.bytes().all(is_path_byte) => return Err(AddressError::Invalid),
                _ => segments.push(segment.to_string()),
            }
        }
        Ok(Self {
            scheme,
            host,
            port,
            private,
            path: segments,
        })
    }

    fn schemes(&self) -> Vec<&'static str> {
        match self.scheme {
            Some(scheme) => vec![scheme],
            None if self.private => vec!["http", "https"],
            None => vec!["https"],
        }
    }

    fn base(&self, scheme: &str) -> String {
        let mut base = format!("{scheme}://{}", self.host);
        let usual = if scheme == "https" { 443 } else { 80 };
        if let Some(port) = self.port.filter(|port| *port != usual) {
            base.push_str(&format!(":{port}"));
        }
        for segment in &self.path {
            base.push('/');
            base.push_str(segment);
        }
        base
    }
}

/// `http:/host` and `http:host` are slips of the hand; `localhost:4000` has no
/// scheme at all.
fn split_scheme(text: &str) -> Result<(Option<&'static str>, &str), AddressError> {
    for (name, scheme) in [("https:", "https"), ("http:", "http")] {
        if text
            .get(..name.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(name))
        {
            return Ok((Some(scheme), &text[name.len()..]));
        }
    }
    match text.split_once("://") {
        Some((other, _)) if !other.contains(['/', '?', '#']) => Err(AddressError::Protocol),
        _ => Ok((None, text)),
    }
}

fn split_port(authority: &str) -> Result<(String, Option<u16>), AddressError> {
    // An IPv6 address without its brackets.
    if authority.parse::<Ipv6Addr>().is_ok() {
        return Ok((format!("[{authority}]"), None));
    }
    let (host, port) = match authority.rfind(']') {
        Some(end) => {
            let (host, rest) = authority.split_at(end + 1);
            match rest.strip_prefix(':') {
                Some(port) => (host, port),
                None if rest.is_empty() => (host, ""),
                None => return Err(AddressError::Invalid),
            }
        }
        None => authority.split_once(':').unwrap_or((authority, "")),
    };
    let port = match port {
        "" => None,
        digits if digits.bytes().all(|b| b.is_ascii_digit()) => Some(
            digits
                .parse::<u16>()
                .ok()
                .filter(|port| *port != 0)
                .ok_or(AddressError::Invalid)?,
        ),
        _ => return Err(AddressError::Invalid),
    };
    Ok((host.to_ascii_lowercase(), port))
}

/// The host as it is used, and whether it is this computer or a private
/// network.
fn read_host(host: &str) -> Result<(String, bool), AddressError> {
    if let Some(inner) = host.strip_prefix('[') {
        let ip: Ipv6Addr = inner
            .strip_suffix(']')
            .and_then(|ip| ip.parse().ok())
            .ok_or(AddressError::Invalid)?;
        // Servers print the address they listen on, which nothing can call.
        if ip.is_unspecified() {
            return Ok(("[::1]".to_string(), true));
        }
        let private = match ip.to_ipv4_mapped() {
            Some(ip) => is_private(ip),
            None => ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local(),
        };
        return Ok((format!("[{ip}]"), private));
    }
    if let Ok(ip) = host.parse::<Ipv4Addr>() {
        if ip.is_unspecified() {
            return Ok(("127.0.0.1".to_string(), true));
        }
        return Ok((host.to_string(), is_private(ip)));
    }
    let plain = host.split('.').all(|label| {
        !label.is_empty()
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    });
    if !plain {
        return Err(AddressError::Invalid);
    }
    // All digits and dots, but not an address: a client could read it as some
    // other number's address.
    if host.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return Err(AddressError::Invalid);
    }
    let private = !host.contains('.')
        || [".localhost", ".local", ".lan", ".internal", ".home.arpa"]
            .iter()
            .any(|end| host.ends_with(end));
    Ok((host.to_string(), private))
}

fn is_private(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    // 100.64.0.0/10 is what Tailscale and similar networks hand out.
    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || (a == 100 && (64..128).contains(&b))
}

fn is_path_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"-._~%!$&'()*+,;=:@".contains(&byte)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(raw: &str) -> Vec<String> {
        candidates(raw)
            .unwrap_or_else(|e| panic!("{raw:?}: {e}"))
            .iter()
            .map(ApiRoot::with_v1)
            .collect()
    }

    fn first(raw: &str) -> ApiRoot {
        candidates(raw).unwrap().remove(0)
    }

    #[test]
    fn any_form_of_one_address_reaches_the_same_place() {
        for raw in [
            "localhost:4000",
            " \"http://localhost:4000/\" ",
            "http://localhost:4000//v1//",
            "http://localhost:4000/v1/v1",
            "http:/localhost:4000/v1",
            "HTTP://LOCALHOST:4000/V1/",
            "http://localhost:4000/v1/chat/completions",
            "http://localhost:4000/v1/messages/",
            "http://localhost:4000/v1/models?x=1#y",
            "http:\\\\localhost:4000\\v1",
            "//localhost:4000",
            "<http://localhost:4000/v1>,",
            "localhost:4000/v1/audio/transcriptions",
            "http://localhost:4000/v1/responses\n",
        ] {
            assert_eq!(
                first(raw).url("chat/completions"),
                "http://localhost:4000/v1/chat/completions",
                "{raw:?}"
            );
        }
    }

    #[test]
    fn a_path_that_belongs_to_the_server_stays() {
        for (raw, chat) in [
            (
                "https://openrouter.ai/api/v1",
                "https://openrouter.ai/api/v1/chat/completions",
            ),
            (
                "openrouter.ai/api",
                "https://openrouter.ai/api/v1/chat/completions",
            ),
            (
                "https://host/openai/v1",
                "https://host/openai/v1/chat/completions",
            ),
            (
                "https://host/api/paas/v4",
                "https://host/api/paas/v4/chat/completions",
            ),
            (
                "https://host/v1beta/openai/",
                "https://host/v1beta/openai/chat/completions",
            ),
            (
                "https://host/Team-A/v1",
                "https://host/Team-A/v1/chat/completions",
            ),
            ("[::1]:4000", "http://[::1]:4000/v1/chat/completions"),
            ("::1", "http://[::1]/v1/chat/completions"),
        ] {
            assert_eq!(first(raw).url("chat/completions"), chat, "{raw:?}");
        }
        assert_eq!(
            all("https://host/api/paas/v4"),
            ["https://host/api/paas/v4"]
        );
    }

    #[test]
    fn a_public_address_is_never_offered_over_http_unless_typed() {
        assert_eq!(
            all("api.example.com"),
            ["https://api.example.com/v1", "https://api.example.com"]
        );
        assert_eq!(first("8.8.8.8:8000").with_v1(), "https://8.8.8.8:8000/v1");
        for raw in [
            "api.example.com",
            "8.8.8.8:8000",
            "100.1.2.3",
            "local.example.com",
        ] {
            assert!(
                candidates(raw).unwrap().iter().all(ApiRoot::is_https),
                "{raw}"
            );
        }
        assert_eq!(
            all("http://api.example.com/v1"),
            ["http://api.example.com/v1", "http://api.example.com"]
        );
    }

    #[test]
    fn a_private_address_gives_http_first() {
        for (raw, root) in [
            ("192.168.1.5:8000", "http://192.168.1.5:8000/v1"),
            ("box.local:8000", "http://box.local:8000/v1"),
            ("gpubox:8000", "http://gpubox:8000/v1"),
            ("100.101.2.3:11434", "http://100.101.2.3:11434/v1"),
            ("[fd00::1]:80", "http://[fd00::1]/v1"),
            ("0.0.0.0:8000", "http://127.0.0.1:8000/v1"),
        ] {
            let roots = all(raw);
            assert_eq!(roots[0], root, "{raw}");
            assert!(roots.iter().any(|r| r.starts_with("https://")), "{raw}");
        }
        assert_eq!(
            all("https://localhost:4000"),
            ["https://localhost:4000/v1", "https://localhost:4000"]
        );
    }

    #[test]
    fn what_cannot_be_put_right_is_refused_without_repeating_it() {
        for (raw, error) in [
            ("  ", AddressError::Empty),
            ("\"\"", AddressError::Empty),
            ("http://user:hunter2@host/v1", AddressError::Credentials),
            ("hunter2@host", AddressError::Credentials),
            ("ftp://host", AddressError::Protocol),
            ("ws://host/v1", AddressError::Protocol),
            ("http://", AddressError::Invalid),
            ("http://host:99999", AddressError::Invalid),
            ("http://host:key", AddressError::Invalid),
            ("two words", AddressError::Invalid),
            ("http://host/../v1", AddressError::Invalid),
            ("http://ho$t", AddressError::Invalid),
            ("127.1", AddressError::Invalid),
        ] {
            assert_eq!(candidates(raw), Err(error), "{raw:?}");
            assert!(!error.to_string().contains("hunter2"));
        }
    }

    #[test]
    fn each_app_gets_the_form_it_expects() {
        for raw in ["http://h:1", "http://h:1/v1", "http://h:1/v1/messages"] {
            let root = first(raw);
            assert_eq!(root.with_v1(), "http://h:1/v1");
            assert_eq!(root.without_v1(), "http://h:1");
            assert_eq!(root.url("messages"), "http://h:1/v1/messages");
        }
        // Claude Code would ask below the version, so the check does too.
        assert_eq!(
            first("https://h/api/paas/v4").url("messages"),
            "https://h/api/paas/v4/v1/messages"
        );
    }

    #[test]
    fn every_root_reads_back_from_its_saved_form() {
        for raw in [
            "localhost:4000",
            "http://h/v1",
            "https://h/api/paas/v4",
            "https://h/v1beta/openai",
            "https://h/openai",
        ] {
            for root in candidates(raw).unwrap() {
                assert_eq!(
                    ApiRoot::saved(&root.to_saved()),
                    Ok(root.clone()),
                    "{root:?}"
                );
            }
        }
        // An address saved before RMA cleaned them.
        assert_eq!(
            ApiRoot::saved("http://localhost:4000")
                .unwrap()
                .url("models"),
            "http://localhost:4000/v1/models"
        );
        assert_eq!(first("http://h:1/x/v1").origin(), "http://h:1");
        assert_eq!(first("http://h:1/x/v1").host(), "h:1");
    }

    #[test]
    fn a_model_list_can_have_its_own_place() {
        let url = |saved, path| models_url(saved, path).unwrap();
        assert_eq!(url("http://h", None), "http://h/v1/models");
        assert_eq!(url("http://h/", None), "http://h/models");
        assert_eq!(
            url("http://h/openai", Some("v1/models")),
            "http://h/openai/v1/models"
        );
        assert_eq!(
            url("http://h/v1", Some("https://list.example/api/models")),
            "https://list.example/api/models"
        );
    }
}

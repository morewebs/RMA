//! What a web page says it is - title, description, site, picture - for the
//! card a link opens, and a picture a reply points at. Fetched only when the
//! user points at one. The address comes from an agent's words, so nothing it
//! names may reach this computer's own network: the address is looked up and
//! checked first, the connection goes to exactly what was checked, and every
//! redirect is a new address checked the same way.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use reqwest::{Client, Url, header, redirect::Policy};
use serde::Serialize;

use crate::supervisor::lock_recovering;

const LIMIT: Duration = Duration::from_secs(5);
const PICTURE_LIMIT: Duration = Duration::from_secs(20);
const MAX_PAGE: usize = 512 * 1024;
/// The small picture on a card, sent inside the answer.
const MAX_THUMB: usize = 1024 * 1024;
/// A picture asked for by itself. Under what another device may answer.
const MAX_PICTURE: usize = 15 * 1024 * 1024;
const MAX_HOPS: usize = 5;
const MAX_CACHED: usize = 128;
const MAX_CACHED_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Preview {
    pub url: String,
    pub site: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// A `data:` address: the console never asks the site itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
}

/// The previews already fetched, newest last. Gone when the daemon ends.
#[derive(Default)]
pub struct Previews(Mutex<VecDeque<(String, Preview)>>);

struct Answer {
    url: Url,
    bytes: Vec<u8>,
    html: bool,
}

/// Fetch `url`, going on past `most` bytes only if `cut` is off, in which
/// case a longer answer is refused.
async fn fetch(url: &str, most: usize, cut: bool, limit: Duration) -> Result<Answer, String> {
    tokio::time::timeout(limit, follow(url, most, cut))
        .await
        .map_err(|_| "The site took too long to answer.".to_string())?
}

async fn follow(url: &str, most: usize, cut: bool) -> Result<Answer, String> {
    let bad = |_| "That is not a web address.".to_string();
    let mut url = Url::parse(url).map_err(bad)?;
    for _ in 0..=MAX_HOPS {
        // Signs in nowhere, whatever the address carries.
        if !url.username().is_empty() || url.password().is_some() {
            return Err("That address carries a sign-in, so it is not opened.".into());
        }
        // No host is excepted: the list an owner allows is for their agents.
        let (host, _, vetted) = crate::bots::agui::resolve_and_vet_target(url.as_str(), &[])
            .await
            .map_err(|_| "That address can't be opened.".to_string())?;
        let client = Client::builder()
            .redirect(Policy::none())
            // A proxy would look the name up again, past the check.
            .no_proxy()
            .resolve(&host, vetted)
            .user_agent("RMA")
            .build()
            .map_err(|e| e.to_string())?;
        let unreachable = |_| "The site could not be reached.".to_string();
        let mut response = client
            .get(url.clone())
            .header(header::ACCEPT, "text/html,image/*;q=0.9,*/*;q=0.5")
            .send()
            .await
            .map_err(unreachable)?;
        if response.status().is_redirection() {
            let next = response
                .headers()
                .get(header::LOCATION)
                .and_then(|to| to.to_str().ok())
                .and_then(|to| url.join(to).ok())
                .ok_or("The site sent this address nowhere.")?;
            url = next;
            continue;
        }
        if !response.status().is_success() {
            return Err(format!("The site answered {}.", response.status().as_u16()));
        }
        let html = response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|kind| kind.to_str().ok())
            .is_some_and(|kind| kind.to_ascii_lowercase().contains("html"));
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(unreachable)? {
            let room = most - bytes.len();
            if chunk.len() > room {
                if !cut {
                    return Err(format!("That is over {} MB.", most / 1024 / 1024));
                }
                bytes.extend_from_slice(&chunk[..room]);
                break;
            }
            bytes.extend_from_slice(&chunk);
        }
        return Ok(Answer { url, bytes, html });
    }
    Err("The site kept sending this address on.".into())
}

impl Preview {
    /// What the address itself says, with nobody asked.
    pub fn unasked(url: &str) -> Result<Self, String> {
        let at = Url::parse(url).map_err(|_| "That is not a web address.".to_string())?;
        Ok(Self {
            url: url.to_string(),
            site: site_of(&at),
            ..Self::default()
        })
    }
}

impl Previews {
    pub async fn of(&self, url: &str) -> Result<Preview, String> {
        if let Some((_, known)) = lock_recovering(&self.0).iter().find(|(key, _)| key == url) {
            return Ok(known.clone());
        }
        let answer = fetch(url, MAX_PAGE, true, LIMIT).await?;
        let mut preview = Preview {
            url: answer.url.to_string(),
            site: site_of(&answer.url),
            ..Preview::default()
        };
        if answer.html {
            let page = String::from_utf8_lossy(&answer.bytes);
            let said = Said::read(&page);
            preview.title = said.title;
            preview.description = said.description;
            if let Some(site) = said.site {
                preview.site = site;
            }
            let picture = said.picture.and_then(|at| answer.url.join(&at).ok());
            if let Some(at) = picture {
                preview.picture = fetch(at.as_str(), MAX_THUMB, false, LIMIT)
                    .await
                    .ok()
                    .and_then(|found| {
                        let mime = crate::images::sniff(&found.bytes)?;
                        Some(format!(
                            "data:{mime};base64,{}",
                            STANDARD.encode(found.bytes)
                        ))
                    });
            }
        }
        let mut kept = lock_recovering(&self.0);
        kept.retain(|(key, _)| key != url);
        kept.push_back((url.to_string(), preview.clone()));
        let weight = |kept: &VecDeque<(String, Preview)>| -> usize {
            let pictures = kept.iter().filter_map(|(_, known)| known.picture.as_ref());
            pictures.map(String::len).sum()
        };
        while kept.len() > MAX_CACHED || (kept.len() > 1 && weight(&kept) > MAX_CACHED_BYTES) {
            kept.pop_front();
        }
        Ok(preview)
    }
}

/// A picture on the web, for a reply that names one: its type and bytes.
pub async fn picture(url: &str) -> Result<(&'static str, Vec<u8>), String> {
    let found = fetch(url, MAX_PICTURE, false, PICTURE_LIMIT).await?;
    let mime = crate::images::sniff(&found.bytes)
        .ok_or("That address is not a PNG, JPEG, GIF or WebP picture.")?;
    Ok((mime, found.bytes))
}

fn site_of(url: &Url) -> String {
    let host = url.host_str().unwrap_or_default();
    host.strip_prefix("www.").unwrap_or(host).to_string()
}

/// What a page's head says of it.
#[derive(Default)]
struct Said {
    title: Option<String>,
    description: Option<String>,
    site: Option<String>,
    picture: Option<String>,
}

impl Said {
    fn read(page: &str) -> Self {
        let mut said = Said::default();
        let mut plain_title = None;
        let mut titled = false;
        let mut plain_description = None;
        // Lowercased byte for byte, so places in one are places in the other.
        let lower = page.to_ascii_lowercase();
        let mut at = 0;
        while let Some(open) = lower[at..].find('<').map(|i| at + i) {
            at = open + 1;
            let tag = &lower[open..];
            if tag.starts_with("<!--") {
                at = tag.find("-->").map_or(lower.len(), |end| open + end + 3);
            } else if let Some(name) = ["<script", "<style"].iter().find(|n| tag.starts_with(**n)) {
                let close = format!("</{}", &name[1..]);
                at = tag.find(&close).map_or(lower.len(), |end| open + end + 2);
            } else if tag.starts_with("<body") {
                break;
            } else if tag.starts_with("<title") && !titled {
                // Only the first is read: a page of unclosed ones would be
                // searched to its end for each.
                titled = true;
                let words = tag.find('>').and_then(|start| {
                    let end = tag[start..].find("</title")?;
                    Some(&page[open + start + 1..open + start + end])
                });
                plain_title = words.and_then(|words| clean(words, 200));
            } else if tag.starts_with("<meta") {
                let (attributes, length) = attributes(&page[open + 5..]);
                at = open + 5 + length;
                let of = |name: &str| {
                    attributes
                        .iter()
                        .find(|(key, _)| key == name)
                        .map(|(_, value)| value.as_str())
                };
                let Some(key) = of("property").or_else(|| of("name")) else {
                    continue;
                };
                let Some(value) = of("content") else {
                    continue;
                };
                let (place, most) = match key.to_ascii_lowercase().as_str() {
                    "og:title" => (&mut said.title, 200),
                    "og:description" => (&mut said.description, 400),
                    "og:site_name" => (&mut said.site, 80),
                    "og:image" | "og:image:url" => (&mut said.picture, 2000),
                    "description" => (&mut plain_description, 400),
                    _ => continue,
                };
                if place.is_none() {
                    *place = clean(value, most);
                }
            }
        }
        said.title = said.title.or(plain_title);
        said.description = said.description.or(plain_description);
        said
    }
}

/// A tag's attributes from just after its name, and how far they ran.
fn attributes(raw: &str) -> (Vec<(String, String)>, usize) {
    let bytes = raw.as_bytes();
    let mut found = Vec::new();
    let mut i = 0;
    let skip = |mut i: usize| {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
            i += 1;
        }
        i
    };
    loop {
        i = skip(i);
        if i >= bytes.len() || bytes[i] == b'>' {
            return (found, i);
        }
        let start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && !matches!(bytes[i], b'=' | b'>' | b'/')
        {
            i += 1;
        }
        if i == start {
            i += 1;
            continue;
        }
        let name = raw[start..i].to_ascii_lowercase();
        let after = skip(i);
        if bytes.get(after) != Some(&b'=') {
            continue;
        }
        i = after + 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let quote = bytes.get(i).copied().filter(|b| matches!(b, b'"' | b'\''));
        if quote.is_some() {
            i += 1;
        }
        let start = i;
        while i < bytes.len()
            && match quote {
                Some(quote) => bytes[i] != quote,
                None => !bytes[i].is_ascii_whitespace() && bytes[i] != b'>',
            }
        {
            i += 1;
        }
        found.push((name, raw[start..i].to_string()));
        // A page can end before the quote does.
        if quote.is_some() && i < bytes.len() {
            i += 1;
        }
    }
}

/// Words fit for a card: entities read, runs of space made one, held short.
fn clean(raw: &str, most: usize) -> Option<String> {
    // No entity is longer than ten letters: past this, nothing is kept.
    let held = raw
        .char_indices()
        .nth(most * 12)
        .map_or(raw, |(end, _)| &raw[..end]);
    let text = entities(held);
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut short: String = words
        .chars()
        .filter(|c| !c.is_control())
        .take(most)
        .collect();
    if words.chars().count() > most {
        short.push('…');
    }
    (!short.is_empty()).then_some(short)
}

fn entities(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest.bytes().take(11).position(|b| b == b';');
        let read = end.and_then(|end| {
            let name = &rest[1..end];
            let c = match name {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                "nbsp" => ' ',
                "ndash" => '\u{2013}',
                "mdash" => '\u{2014}',
                "hellip" => '\u{2026}',
                "lsquo" => '\u{2018}',
                "rsquo" => '\u{2019}',
                "ldquo" => '\u{201C}',
                "rdquo" => '\u{201D}',
                _ => {
                    let number = name.strip_prefix('#')?;
                    let code = match number.strip_prefix(['x', 'X']) {
                        Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                        None => number.parse().ok()?,
                    };
                    char::from_u32(code)?
                }
            };
            Some((c, end))
        });
        match read {
            Some((c, end)) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_read_for_what_it_says_of_itself() {
        let said = Said::read(
            "<!-- <title>no</title> --><head><script>'<title>no</title>'</script>\
             <TITLE>Plain &amp; simple</TITLE><meta name=description content='In  short &#8212; x'>\
             <meta property=\"og:title\" content=\"The > title\"/><meta content=/a.png property=og:image>\
             </head><body><meta property=og:site_name content=late>",
        );
        assert_eq!(said.title.as_deref(), Some("The > title"));
        assert_eq!(said.description.as_deref(), Some("In short \u{2014} x"));
        assert_eq!(said.picture.as_deref(), Some("/a.png"));
        assert_eq!(said.site, None);
        assert_eq!(Said::read("<title>Only &this").title, None);
        assert_eq!(
            Said::read("<title>İ é</title>").title.as_deref(),
            Some("İ é")
        );
        assert_eq!(clean(&"a".repeat(9), 4).as_deref(), Some("aaaa…"));
    }

    #[test]
    fn a_broken_page_ends() {
        for page in [
            "<meta",
            "<meta =",
            "<meta a=\"",
            "<",
            "<title",
            "<!--",
            "<script>",
            "<meta / = >",
        ] {
            Said::read(page);
        }
    }

    #[test]
    fn a_page_made_to_be_slow_is_read_at_once() {
        let started = std::time::Instant::now();
        let flood = "&".repeat(MAX_PAGE);
        Said::read(&format!("<meta name=description content=\"{flood}\">"));
        Said::read(&"<title>".repeat(MAX_PAGE / 7));
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[tokio::test]
    async fn this_computers_own_network_is_out_of_reach() {
        for url in [
            "http://127.0.0.1/",
            "http://localhost:4000/x",
            "http://10.0.0.1/",
            "http://169.254.169.254/latest/meta-data",
            "http://[::1]/",
            "http://[::ffff:127.0.0.1]/",
            "http://[64:ff9b::a9fe:a9fe]/",
            "http://[2002:7f00:1::]/",
            "http://2130706433/",
            "http://a:b@example.com/",
            "file:///etc/passwd",
            "ftp://example.com/",
        ] {
            assert!(fetch(url, 10, true, LIMIT).await.is_err(), "{url}");
        }
    }
}

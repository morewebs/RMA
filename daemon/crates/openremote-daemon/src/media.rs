//! What an agent puts in front of the user: pictures, sound, video and
//! documents. Typed by their own bytes, held to a size, and kept in the blob
//! store under the chat, the way `images.rs` keeps pictures.
//!
//! Also the rules for which files of this computer may be read into a chat,
//! and how a reply's own words point at them.

use std::collections::HashSet;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use openremote_core::blobs::Blobs;
use openremote_core::{MediaRef, SessionId};

const MB: u64 = 1024 * 1024;

/// The most any kind may weigh: read no further than this.
const MAX_BYTES: u64 = 64 * MB;

/// A document read for its preview.
pub const MAX_DOCUMENT_BYTES: u64 = 10 * MB;

/// Local files one reply brings with it, at most.
const MAX_PER_REPLY: usize = 12;

/// Files one reply may have looked at, kept or not.
const MAX_TRIED: usize = 40;

/// What the files of one reply weigh together, at most.
const MAX_REPLY_BYTES: u64 = 100 * MB;

/// A file read and typed, ready to keep or to answer with.
#[derive(Debug)]
pub struct Found {
    pub mime: &'static str,
    pub name: String,
    pub bytes: Vec<u8>,
}

/// The size a kind is held to.
fn limit(mime: &str) -> u64 {
    match mime.split('/').next() {
        Some("image") => crate::images::MAX_TOOL_IMAGE_BYTES as u64,
        Some("audio" | "video") => MAX_BYTES,
        _ => MAX_DOCUMENT_BYTES,
    }
}

/// Whether a kind is one a reply may show in its own words: seen or heard,
/// not read.
fn is_media(mime: &str) -> bool {
    ["image/", "audio/", "video/"]
        .iter()
        .any(|kind| mime.starts_with(kind))
}

/// What a file is, from its bytes. Only words are told apart by name: a page
/// and a note are both plain text inside. An SVG is text here, never a
/// picture, for it can carry script.
pub fn sniff(bytes: &[u8], name: &str) -> Option<&'static str> {
    if let Some(picture) = crate::images::sniff(bytes) {
        return Some(picture);
    }
    if bytes.starts_with(b"%PDF-") {
        return Some("application/pdf");
    }
    if bytes.starts_with(b"ID3") || is_mp3_frame(bytes) {
        return Some("audio/mpeg");
    }
    if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WAVE" {
        return Some("audio/wav");
    }
    if bytes.starts_with(b"fLaC") {
        return Some("audio/flac");
    }
    let head = &bytes[..bytes.len().min(4096)];
    let holds = |mark: &[u8]| head.windows(mark.len()).any(|w| w == mark);
    if bytes.starts_with(b"OggS") {
        let sound = holds(b"OpusHead") || holds(b"\x01vorbis") || holds(b"\x7fFLAC");
        return (sound && !holds(b"\x80theora")).then_some("audio/ogg");
    }
    if bytes.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        return holds(b"webm").then_some("video/webm");
    }
    if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" {
        return match &bytes[8..12] {
            b"M4A " | b"M4B " => Some("audio/mp4"),
            b"isom" | b"iso2" | b"iso3" | b"iso4" | b"iso5" | b"iso6" | b"mp41" | b"mp42"
            | b"avc1" | b"M4V " | b"MSNV" | b"dash" | b"cmfc" => Some("video/mp4"),
            _ => None,
        };
    }
    words(bytes, name)
}

/// An MPEG layer III frame header: how an MP3 without tags begins.
fn is_mp3_frame(bytes: &[u8]) -> bool {
    bytes.len() >= 4
        && bytes[0] == 0xFF
        && bytes[1] & 0xE0 == 0xE0
        && (bytes[1] >> 3) & 3 != 1
        && (bytes[1] >> 1) & 3 == 1
        && !matches!(bytes[2] >> 4, 0 | 0xF)
        && (bytes[2] >> 2) & 3 != 3
}

fn words(bytes: &[u8], name: &str) -> Option<&'static str> {
    let text = std::str::from_utf8(bytes).ok()?;
    if text.contains('\0') {
        return None;
    }
    let ending = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    Some(match ending.as_deref() {
        Some("html" | "htm") => "text/html",
        Some("md" | "markdown") => "text/markdown",
        _ => "text/plain",
    })
}

/// Open a file and nothing else. Opening a named pipe waits for its writer,
/// so what is there is asked first, and on Unix the open itself never waits.
fn open(path: &Path) -> std::io::Result<std::fs::File> {
    let not_a_file = || std::io::Error::other("it is not a file");
    if !std::fs::metadata(path)?.is_file() {
        return Err(not_a_file());
    }
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, libc::O_NONBLOCK);
    let file = options.open(path)?;
    match file.metadata()?.is_file() {
        true => Ok(file),
        false => Err(not_a_file()),
    }
}

/// Whether a file starts as a picture, sound or film does, and weighs no more
/// than `room`: asked before any of it is read whole.
fn may_be_media(path: &Path, room: u64) -> bool {
    let Ok(file) = open(path) else {
        return false;
    };
    if file.metadata().map_or(true, |about| about.len() > room) {
        return false;
    }
    let mut head = Vec::new();
    file.take(4096).read_to_end(&mut head).is_ok() && sniff(&head, "").is_some_and(is_media)
}

/// Read a file whole, if it is one the chat can show. The answer to anything
/// else is a sentence for the agent or the user.
pub fn read(path: &Path) -> Result<Found, String> {
    let name = clean_name(&path.file_name().unwrap_or_default().to_string_lossy());
    let gone = |e: std::io::Error| format!("{name} can't be read: {e}");
    let file = open(path).map_err(gone)?;
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(gone)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(format!("{name} is over {} MB.", MAX_BYTES / MB));
    }
    let Some(mime) = sniff(&bytes, &name) else {
        return Err(format!("{name} is not a kind of file the chat can show."));
    };
    let most = limit(mime);
    if bytes.len() as u64 > most {
        return Err(format!("{name} is over {} MB.", most / MB));
    }
    if mime.starts_with("text/") && holds_a_key(&bytes) {
        return Err(format!("{name} holds a private key, so it is not shown."));
    }
    Ok(Found { mime, name, bytes })
}

/// A file read for its preview: any kind the chat shows, held to a document's
/// size.
pub fn read_document(path: &Path) -> Result<Found, String> {
    let size = std::fs::metadata(path).map_or(0, |about| about.len());
    let found = (size <= MAX_DOCUMENT_BYTES)
        .then(|| read(path))
        .transpose()?
        .filter(|found| found.bytes.len() as u64 <= MAX_DOCUMENT_BYTES);
    found.ok_or_else(|| format!("That file is over {} MB.", MAX_DOCUMENT_BYTES / MB))
}

/// Keep a file for a chat: what its events name it by.
pub fn keep(
    blobs: &Blobs,
    owner: SessionId,
    found: &Found,
    caption: Option<String>,
    source: Option<String>,
) -> std::io::Result<MediaRef> {
    let blob = crate::images::sha256_hex(&found.bytes);
    blobs.put(&blob, found.mime, &found.bytes, owner)?;
    Ok(MediaRef {
        blob,
        mime: found.mime.to_string(),
        name: found.name.clone(),
        size: found.bytes.len() as u64,
        caption: caption.filter(|c| !c.trim().is_empty()),
        source,
    })
}

/// A name fit to print: no control characters, no more than a line of it.
fn clean_name(name: &str) -> String {
    name.chars().filter(|c| !c.is_control()).take(200).collect()
}

fn holds_a_key(bytes: &[u8]) -> bool {
    let mark = b"PRIVATE KEY-----";
    bytes.windows(mark.len()).any(|w| w == mark)
}

/// The path an address names, or None when it names none this computer may
/// even look at. A share on another machine (`\\host\share`) and a device
/// (`\\.\`) are turned away before anything touches them: only asking
/// Windows about a share sends that machine the user's sign-in.
pub fn path_of(address: &str, workspace: Option<&Path>) -> Option<PathBuf> {
    let address = address.trim();
    let rest = match address.get(..7) {
        Some(scheme) if scheme.eq_ignore_ascii_case("file://") => {
            let rest = &address[7..];
            let drive = rest.as_bytes();
            // file:///C:/x names C:/x.
            if drive.len() > 2 && drive[0] == b'/' && drive[2] == b':' {
                &rest[1..]
            } else if rest.starts_with('/') {
                rest
            } else {
                return None;
            }
        }
        _ => address,
    };
    let is_sep = |b: &u8| matches!(b, b'/' | b'\\');
    if rest.is_empty()
        || rest.contains('\0')
        || rest.bytes().take(2).filter(|b| is_sep(b)).count() == 2
    {
        return None;
    }
    // A scheme, unless it is the one letter of a drive.
    if let Some((before, _)) = rest.split_once(':') {
        if before.len() != 1 && !before.contains(['/', '\\', '.', ' ']) {
            return None;
        }
    }
    if let Some(home) = rest.strip_prefix("~/").or_else(|| rest.strip_prefix("~\\")) {
        // Joining a whole path would replace the home folder with it.
        if home.starts_with(['/', '\\'])
            || matches!(
                Path::new(home).components().next(),
                Some(Component::Prefix(_))
            )
        {
            return None;
        }
        let base = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
        return Some(PathBuf::from(base).join(home));
    }
    let path = Path::new(rest);
    if path.is_absolute() {
        return Some(path.to_path_buf());
    }
    // `\x` and `C:x` on Windows are neither whole nor under the workspace.
    if path.has_root() || matches!(path.components().next(), Some(Component::Prefix(_))) {
        return None;
    }
    Some(workspace?.join(path))
}

/// The real place of a path, links followed. An address may be written as a
/// web one is (`my%20chart.png`), so that reading is tried second.
fn real(address: &str, workspace: Option<&Path>) -> Result<PathBuf, String> {
    let place = |address: &str| std::fs::canonicalize(path_of(address, workspace)?).ok();
    place(address)
        .or_else(|| place(&percent_decoded(address)?))
        .filter(|path| !is_remote(path))
        .ok_or_else(|| format!("There is no file at {}.", clean_name(address)))
}

fn unguarded(path: &Path) -> Result<(), String> {
    match guarded(path) {
        true => Err("That file can hold secrets, so it is not shown.".into()),
        false => Ok(()),
    }
}

fn anywhere(address: &str, workspace: Option<&Path>) -> Result<PathBuf, String> {
    let found = real(address, workspace)?;
    unguarded(&found).map(|()| found)
}

/// A place on another machine, reached through a link or a mapped drive.
#[cfg(windows)]
fn is_remote(path: &Path) -> bool {
    use std::path::Prefix;
    match path.components().next() {
        Some(Component::Prefix(prefix)) => {
            !matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
        }
        _ => true,
    }
}

#[cfg(not(windows))]
fn is_remote(_: &Path) -> bool {
    false
}

fn percent_decoded(address: &str) -> Option<String> {
    if !address.contains('%') {
        return None;
    }
    let bytes = address.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let pair = bytes
            .get(i + 1..i + 3)
            .filter(|_| bytes[i] == b'%')
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        out.push(pair.unwrap_or(bytes[i]));
        i += if pair.is_some() { 3 } else { 1 };
    }
    String::from_utf8(out).ok()
}

/// Whether a path is one that keeps secrets: environment files, private keys,
/// a repository's insides, saved sign-ins. Asked of the real path, so no link
/// or short name hides one.
fn guarded(path: &Path) -> bool {
    let mut parts: Vec<String> = path
        .components()
        .filter_map(|part| match part {
            Component::Normal(name) => Some(name.to_string_lossy().to_lowercase()),
            _ => None,
        })
        .collect();
    // On Windows a colon in a name is a hidden stream of the file before it.
    if cfg!(windows) && parts.iter().any(|part| part.contains(':')) {
        return true;
    }
    let Some(name) = parts.pop() else {
        return true;
    };
    let inside = [
        ".git",
        ".ssh",
        ".gnupg",
        ".aws",
        ".azure",
        ".kube",
        ".openremote",
    ];
    let private = [
        ".npmrc",
        ".netrc",
        "_netrc",
        ".pypirc",
        ".pgpass",
        ".git-credentials",
        ".git",
    ];
    let endings = [
        ".pem",
        ".key",
        ".pfx",
        ".p12",
        ".ppk",
        ".jks",
        ".keystore",
        ".kdbx",
    ];
    let keys = ["id_rsa", "id_dsa", "id_ecdsa", "id_ed25519"];
    parts.iter().any(|part| inside.contains(&part.as_str()))
        || private.contains(&name.as_str())
        || name.starts_with(".env")
        || endings.iter().any(|ending| name.ends_with(ending))
        || keys.iter().any(|key| name == *key)
}

/// A file the agent asks to show. It can read the file anyway, so any place
/// will do that does not keep secrets.
pub fn to_show(
    address: &str,
    workspace: Option<&Path>,
    roots: &[PathBuf],
) -> Result<Found, String> {
    let path = match within(address, workspace, roots) {
        Ok(path) => path,
        Err(_) => anywhere(address, workspace)?,
    };
    read(&path)
}

/// A file inside one of `roots`, wherever its links lead.
pub fn within(
    address: &str,
    workspace: Option<&Path>,
    roots: &[PathBuf],
) -> Result<PathBuf, String> {
    // The chat's own RMA folder sits under a guarded name, so the places are
    // compared first and only what is below them is asked about secrets.
    let found = real(address, workspace)?;
    // One place can hold another: a chat in the home folder holds its own RMA
    // folder. What any of them allows is allowed.
    let mut said = Err("That file is outside this chat's folder.".to_string());
    for root in roots
        .iter()
        .filter_map(|root| std::fs::canonicalize(root).ok())
    {
        if let Ok(below) = found.strip_prefix(&root) {
            said = unguarded(below);
            if said.is_ok() {
                break;
            }
        }
    }
    said.map(|()| found)
}

/// The pictures, sound and video of this computer that a reply names in its
/// words, kept for the chat. One that can't be shown is left out, and its
/// words stay as they are.
pub fn of_reply(
    blobs: &Blobs,
    owner: SessionId,
    text: &str,
    workspace: Option<&Path>,
    roots: &[PathBuf],
) -> Vec<MediaRef> {
    let mut kept: Vec<MediaRef> = Vec::new();
    let mut room = MAX_REPLY_BYTES;
    let mut tried = HashSet::new();
    for (label, address) in embeds(text) {
        if kept.len() == MAX_PER_REPLY || tried.len() == MAX_TRIED {
            break;
        }
        if !tried.insert(address) {
            continue;
        }
        let Some(found) = within(address, workspace, roots)
            .ok()
            .filter(|path| may_be_media(path, room))
            .and_then(|path| read(&path).ok())
            .filter(|found| is_media(found.mime))
        else {
            continue;
        };
        let Some(left) = room.checked_sub(found.bytes.len() as u64) else {
            continue;
        };
        match keep(
            blobs,
            owner,
            &found,
            Some(label.into()),
            Some(address.into()),
        ) {
            Ok(media) => {
                room = left;
                kept.push(media);
            }
            Err(e) => eprintln!("session {owner}: a reply's file wasn't kept: {e}"),
        }
    }
    kept
}

/// Every `![label](address)` of a reply that is not inside code, as the
/// console's `markdown.js` reads them: the address up to a space or the
/// closing bracket, or anything between angle brackets.
fn embeds(text: &str) -> Vec<(&str, &str)> {
    let mut found = Vec::new();
    let mut fenced = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        let mut rest = line;
        while let Some(at) = rest.find(['`', '!']) {
            if rest.as_bytes()[at] == b'`' {
                let after = &rest[at + 1..];
                // A lone backtick is only a backtick.
                rest = match after.find('`').filter(|end| *end > 0) {
                    Some(end) => &after[end + 1..],
                    None => after,
                };
                continue;
            }
            let after = &rest[at + 1..];
            rest = after;
            let Some((label, tail)) = after
                .strip_prefix('[')
                .and_then(|inner| inner.split_once(']'))
            else {
                continue;
            };
            let Some(inner) = tail.strip_prefix('(') else {
                continue;
            };
            let address = match inner.strip_prefix('<') {
                Some(angled) => angled.split_once('>').map(|(address, _)| address),
                None => inner
                    .find(|c: char| c == ')' || c.is_whitespace())
                    .map(|end| &inner[..end]),
            };
            let Some(address) = address.filter(|a| !a.is_empty()) else {
                continue;
            };
            let starts = |scheme: &str| {
                address
                    .get(..scheme.len())
                    .is_some_and(|s| s.eq_ignore_ascii_case(scheme))
            };
            if !starts("https://") && !starts("http://") {
                found.push((label, address));
            }
            rest = inner;
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nrest of a png";

    #[test]
    fn a_file_is_typed_by_its_own_bytes() {
        for (bytes, name, mime) in [
            (PNG, "a.txt", Some("image/png")),
            (b"ID3\x04tag".as_slice(), "a", Some("audio/mpeg")),
            (&[0xFF, 0xFB, 0x90, 0x00], "a", Some("audio/mpeg")),
            (b"RIFF\0\0\0\0WAVEfmt ", "a", Some("audio/wav")),
            (b"fLaC\0", "a", Some("audio/flac")),
            (b"OggS..OpusHead", "a", Some("audio/ogg")),
            (b"OggS..\x80theora", "a", None),
            (b"\0\0\0\x20ftypM4A ", "a", Some("audio/mp4")),
            (b"\0\0\0\x20ftypisom", "a", Some("video/mp4")),
            (b"\0\0\0\x20ftypheic", "a", None),
            (b"\x1A\x45\xDF\xA3\x42\x82\x84webm", "a", Some("video/webm")),
            (b"\x1A\x45\xDF\xA3\x42\x82matroska", "a", None),
            (b"%PDF-1.7", "a", Some("application/pdf")),
            (b"<p>hi", "a.HTML", Some("text/html")),
            (b"# hi", "a.md", Some("text/markdown")),
            (b"<svg onload=alert(1)>", "a.svg", Some("text/plain")),
            (b"a\0b", "a.txt", None),
            (&[0xFF, 0xFE, 0x00], "a.png", None),
        ] {
            assert_eq!(sniff(bytes, name), mime, "{name} {bytes:?}");
        }
    }

    #[test]
    fn a_share_or_another_scheme_is_never_a_path() {
        let work = Path::new("/work");
        for address in [
            r"\\evil\share\a.png",
            "//evil/share/a.png",
            r"\/evil/a.png",
            r"\\.\pipe\x",
            r"\\?\UNC\evil\a.png",
            "file://evil/share/a.png",
            "file:////evil/share/a.png",
            "FILE://evil/a.png",
            "https://example.com/a.png",
            "javascript:alert(1)",
            "data:image/png;base64,AA",
            r"~/\\evil\share\a.png",
            "~///evil/share/a.png",
            r"~\\\evil\share\a.png",
            "~//etc/passwd",
            "",
        ] {
            assert_eq!(path_of(address, Some(work)), None, "{address}");
        }
        assert_eq!(path_of("a/b.png", Some(work)), Some(work.join("a/b.png")));
        assert_eq!(path_of("a/b.png", None), None);
    }

    #[test]
    fn a_reply_only_loads_from_its_own_places() {
        let dir = tempfile::tempdir().unwrap();
        let (work, other) = (dir.path().join("work"), dir.path().join("other"));
        std::fs::create_dir_all(work.join(".git")).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        for file in [
            work.join("a b.png"),
            work.join(".env.png"),
            work.join(".git/x.png"),
            other.join("secret.png"),
        ] {
            std::fs::write(file, PNG).unwrap();
        }
        std::fs::write(work.join("notes.md"), "# words").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(other.join("secret.png"), work.join("link.png")).unwrap();

        let blobs = Blobs::new(&dir.path().join("data"));
        let chat = SessionId::new();
        let text = "Here ![Chart](a%20b.png) and ![](<a b.png>)\n![no](../other/secret.png) \
                    ![no](link.png) ![no](.env.png) ![no](.git/x.png) ![no](notes.md) ![no](gone.png)";
        let kept = of_reply(&blobs, chat, text, Some(&work), std::slice::from_ref(&work));
        let sources: Vec<_> = kept.iter().map(|m| m.source.as_deref().unwrap()).collect();
        assert_eq!(sources, ["a%20b.png", "a b.png"]);
        assert_eq!(kept[0].caption.as_deref(), Some("Chart"));
        assert_eq!(kept[1].caption, None);
        assert_eq!(kept[0].name, "a b.png");
        assert!(blobs.held_by(&kept[0].blob, chat));
    }

    #[test]
    fn secrets_are_not_shown_wherever_they_are() {
        let dir = tempfile::tempdir().unwrap();
        for (name, body) in [
            (".env", "A=1"),
            (".env.local", "A=1"),
            ("server.pem", "x"),
            ("id_ed25519", "x"),
            ("notes.txt", "-----BEGIN OPENSSH PRIVATE KEY-----"),
        ] {
            std::fs::write(dir.path().join(name), body).unwrap();
            assert!(to_show(name, Some(dir.path()), &[]).is_err(), "{name}");
        }
        std::fs::write(dir.path().join("ok.txt"), "fine").unwrap();
        assert_eq!(
            to_show("ok.txt", Some(dir.path()), &[]).unwrap().mime,
            "text/plain"
        );
    }

    #[test]
    fn a_colon_in_a_folder_name_hides_no_secret() {
        for path in ["/w/a:b/.env", "/w/a:b/.git/config", "/w/a:b/id_rsa"] {
            assert!(guarded(Path::new(path)), "{path}");
        }
        assert_eq!(guarded(Path::new("/w/a:b/c.png")), cfg!(windows));
    }

    #[test]
    fn a_folder_inside_another_place_keeps_its_own_leave() {
        let home = tempfile::tempdir().unwrap();
        let own = home.path().join(".openremote").join("chat");
        std::fs::create_dir_all(&own).unwrap();
        std::fs::write(own.join("a.png"), PNG).unwrap();
        let address = ".openremote/chat/a.png";
        let roots = [home.path().to_path_buf(), own];
        assert!(within(address, Some(home.path()), &roots).is_ok());
        assert!(within(address, Some(home.path()), &roots[..1]).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_named_pipe_is_turned_away_without_waiting() {
        let dir = tempfile::tempdir().unwrap();
        let pipe = dir.path().join("x.png");
        let name = std::ffi::CString::new(pipe.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        assert!(read(&pipe).is_err());
        assert!(!may_be_media(&pipe, MAX_BYTES));
    }

    #[test]
    fn a_file_is_weighed_and_typed_before_it_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let (picture, words) = (dir.path().join("a.png"), dir.path().join("b.png"));
        std::fs::write(&picture, PNG).unwrap();
        std::fs::write(&words, "words").unwrap();
        assert!(may_be_media(&picture, MAX_BYTES));
        assert!(!may_be_media(&picture, 3));
        assert!(!may_be_media(&words, MAX_BYTES));
    }

    #[test]
    fn a_document_is_held_to_a_smaller_size_than_a_film() {
        let dir = tempfile::tempdir().unwrap();
        let big = dir.path().join("big.txt");
        std::fs::write(&big, vec![b'a'; MAX_DOCUMENT_BYTES as usize + 1]).unwrap();
        assert_eq!(read(&big).unwrap_err(), "big.txt is over 10 MB.");
        assert!(read(dir.path()).is_err());
    }

    #[test]
    fn code_is_not_read_for_pictures() {
        let text = "`![a](a.png)` ![b](b.png \"title\")\n```\n![c](c.png)\n```\n\
                    ![d](https://x.y/d.png) a lone ` then ![e](e.png)! [f](f.png)";
        assert_eq!(embeds(text), [("b", "b.png"), ("e", "e.png")]);
    }
}

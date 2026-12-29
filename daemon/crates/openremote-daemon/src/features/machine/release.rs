//! RMA's releases as this computer can run them: which one is the newest, and
//! getting one whose signature is RMA's.
//!
//! Each release has the daemon for every system with a signature beside it. The
//! signature names the release and the file, so an older or another system's
//! program is refused even when it is really RMA's.

use std::io;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use futures_util::StreamExt;
use minisign_verify::{PublicKey, Signature};
use openremote_core::{UPDATE_KEY, fsx};
use tokio::io::AsyncWriteExt;

use crate::app_updates::parse_stable_version;
use crate::keep::Place;
use crate::shutdown::note;

const RELEASES: &str = "https://github.com/morewebs/RMA/releases";
const MAX_SIGNATURE: usize = 4 * 1024;
const MAX_PROGRAM: u64 = 400 * 1024 * 1024;
/// Left free on the disk after a download, for the chats that work there.
const SPARE: u64 = 200 * 1024 * 1024;

/// Why a release did not get here. The console has words for each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Refused {
    /// It could not be fetched.
    Download,
    /// It is not RMA's program for this computer.
    Check,
    /// The disk is too full.
    Space,
}

impl Refused {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::Download => "download",
            Self::Check => "check",
            Self::Space => "space",
        }
    }
}

/// This system's daemon, by its name in a release.
fn asset() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Some("openremote-daemon-linux-x86_64"),
        ("linux", "aarch64") => Some("openremote-daemon-linux-aarch64"),
        ("macos", _) => Some("openremote-daemon-macos-universal"),
        ("windows", "x86_64") => Some("openremote-daemon-windows-x64.exe"),
        _ => None,
    }
}

pub(super) fn possible() -> bool {
    asset().is_some() && public_key(UPDATE_KEY).is_some()
}

/// Tauri keeps minisign's text files base64-encoded once more.
fn decoded(text: &str) -> Option<String> {
    String::from_utf8(BASE64.decode(text.trim()).ok()?).ok()
}

fn public_key(text: &str) -> Option<PublicKey> {
    PublicKey::decode(&decoded(text)?).ok()
}

/// A signature with the release and the file its signed comment names.
struct Signed {
    signature: Signature,
    version: String,
    file: String,
}

fn signed(text: &str) -> Option<Signed> {
    let signature = Signature::decode(&decoded(text)?).ok()?;
    let said = |key: &str| {
        let mut fields = signature.trusted_comment().split('\t');
        fields.find_map(|field| {
            field
                .strip_prefix(key)?
                .strip_prefix(':')
                .map(str::to_string)
        })
    };
    Some(Signed {
        version: parse_stable_version(&said("version")?)?,
        file: said("file")?,
        signature,
    })
}

fn releases() -> String {
    std::env::var("OPENREMOTE_RELEASES")
        .ok()
        .filter(|url| !url.trim().is_empty())
        .unwrap_or_else(|| RELEASES.to_string())
        .trim_end_matches('/')
        .to_string()
}

fn client() -> Result<reqwest::Client, Refused> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(30))
        .user_agent("openremote-daemon")
        .build()
        .map_err(|_| Refused::Download)
}

/// None when the release has no program for this system.
async fn signature(client: &reqwest::Client, url: &str) -> Result<Option<String>, Refused> {
    let failed = |_| Refused::Download;
    let answer = client.get(url).send().await.map_err(failed)?;
    if answer.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    let mut body = answer.error_for_status().map_err(failed)?.bytes_stream();
    let mut text = Vec::new();
    while let Some(part) = body.next().await {
        text.extend_from_slice(&part.map_err(failed)?);
        if text.len() > MAX_SIGNATURE {
            return Err(Refused::Check);
        }
    }
    String::from_utf8(text)
        .map(Some)
        .map_err(|_| Refused::Check)
}

/// The newest release with a program for this system. Only a hint: what is
/// installed is checked in full by [`fetch`].
pub(super) async fn newest() -> Result<Option<String>, Refused> {
    let Some(asset) = asset() else {
        return Ok(None);
    };
    let url = format!("{}/latest/download/{asset}.sig", releases());
    let said = signature(&client()?, &url).await?;
    Ok(said
        .and_then(|text| signed(&text))
        .map(|signed| signed.version))
}

/// Puts one release's program in its place, once it is certain that it is
/// RMA's, of that release, for this system, and that it runs here.
pub(super) async fn fetch(place: &Place, version: &str) -> Result<(), Refused> {
    let asset = asset().ok_or(Refused::Check)?;
    let key = public_key(UPDATE_KEY).ok_or(Refused::Check)?;
    let client = client()?;
    let url = format!("{}/download/v{version}/{asset}", releases());
    let said = signature(&client, &format!("{url}.sig")).await?;
    let signed = signed(&said.ok_or(Refused::Download)?).ok_or(Refused::Check)?;
    if signed.version != version || signed.file != asset {
        return Err(Refused::Check);
    }

    let program = place.program(version);
    let folder = program.parent().ok_or(Refused::Check)?;
    let _ = std::fs::remove_dir_all(folder);
    fsx::create_private_dir(&place.versions()).map_err(disk)?;
    fsx::create_private_dir(folder).map_err(disk)?;
    let got = async {
        download(&client, &url, &key, &signed.signature, &program).await?;
        runs(&program, version).await
    }
    .await;
    if got.is_err() {
        let _ = std::fs::remove_dir_all(folder);
    }
    got
}

/// What went wrong with a file. Only a full disk is one for the user to clear.
pub(super) fn disk(e: io::Error) -> Refused {
    note(&format!("rma: could not write a release: {e}"));
    match e.kind() {
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Refused::Space,
        _ => Refused::Download,
    }
}

async fn download(
    client: &reqwest::Client,
    url: &str,
    key: &PublicKey,
    signature: &Signature,
    program: &Path,
) -> Result<(), Refused> {
    let failed = |_| Refused::Download;
    let answer = client.get(url).send().await.map_err(failed)?;
    let answer = answer.error_for_status().map_err(failed)?;
    let size = answer.content_length().unwrap_or(0);
    let free = program
        .parent()
        .and_then(|at| fs2::available_space(at).ok());
    if free.is_some_and(|free| free < size.saturating_add(SPARE)) {
        return Err(Refused::Space);
    }
    let part = program.with_extension("part");
    let mut file = tokio::fs::File::create(&part).await.map_err(disk)?;
    let mut check = key.verify_stream(signature).map_err(|_| Refused::Check)?;
    let mut body = answer.bytes_stream();
    let mut got = 0u64;
    while let Some(bytes) = body.next().await {
        let bytes = bytes.map_err(failed)?;
        got += bytes.len() as u64;
        if got > MAX_PROGRAM {
            return Err(Refused::Check);
        }
        check.update(&bytes);
        file.write_all(&bytes).await.map_err(disk)?;
    }
    if size > 0 && got < size {
        return Err(Refused::Download);
    }
    check.finalize().map_err(|_| Refused::Check)?;
    file.sync_all().await.map_err(disk)?;
    drop(file);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let runnable = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(&part, runnable).map_err(disk)?;
    }
    std::fs::rename(&part, program).map_err(disk)
}

/// A program that cannot start here (a system too old for it) is found out
/// before anything stops.
async fn runs(program: &Path, version: &str) -> Result<(), Refused> {
    let mut command = tokio::process::Command::new(program);
    command
        .arg("--version")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(openremote_harness::creation_flags());
    let answer = tokio::time::timeout(Duration::from_secs(20), command.output()).await;
    let said = match answer {
        Ok(Ok(output)) if output.status.success() => output.stdout,
        _ => return Err(Refused::Check),
    };
    let said = String::from_utf8_lossy(&said);
    if said.split_whitespace().last() == Some(version) {
        Ok(())
    } else {
        Err(Refused::Check)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Made for this test with `tauri signer sign --app-version 0.6.99`. The
    // key signs nothing else.
    const KEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEYzQzlDMDhFQTZDNjE4NTcKUldSWEdNYW1qc0RKODJjSWlPTlN6c3RrQ04weHZpQlk5bnU4M2U0VEV5MGM5cVhZd0FNUU9PWlgK";
    const SIGNATURE: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVSWEdNYW1qc0RKOHlFczF2YStKa09PVW5VNTVJbnpuK3I0WWg0cXkrMm82RWJOMG5mZ2FtbWcwUzlOcWY3ZHppZ3I2TFptMXFSazIxWlJwWVJvZEUrUzdEUnVUajVjVlFnPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzk4NTM4ODYxCWZpbGU6Zi5iaW4JdmVyc2lvbjowLjYuOTkKYndQemlwQ20vMmpNS2tvdEhxQ0lYZGdOMWxZbEFHTG1kMFdrNmQ4NGFiTytKU0dCVnQvWm04aitTSytjYkpVc0pOQmEzK01LdDZJSEhqVkhWK3RHRGc9PQo=";

    #[test]
    fn a_signature_names_its_release_and_its_file() {
        let signed = signed(SIGNATURE).unwrap();
        assert_eq!(signed.version, "0.6.99");
        assert_eq!(signed.file, "f.bin");
        let key = public_key(KEY).unwrap();
        let checks = |bytes: &[u8]| {
            let mut check = key.verify_stream(&signed.signature).unwrap();
            check.update(bytes);
            check.finalize().is_ok()
        };
        assert!(checks(b"hello\n"));
        assert!(!checks(b"hellO\n"));
    }

    #[test]
    fn a_changed_comment_does_not_pass() {
        let text = decoded(SIGNATURE).unwrap().replace("0.6.99", "0.7.99");
        let signed = signed(&BASE64.encode(text)).unwrap();
        assert_eq!(signed.version, "0.7.99");
        let key = public_key(KEY).unwrap();
        let mut check = key.verify_stream(&signed.signature).unwrap();
        check.update(b"hello\n");
        assert!(check.finalize().is_err());
    }

    #[test]
    fn a_signature_without_a_release_is_refused() {
        let text = decoded(SIGNATURE).unwrap().replace("\tversion:0.6.99", "");
        assert!(signed(&BASE64.encode(text)).is_none());
        assert!(signed("nothing").is_none());
    }

    #[test]
    fn only_a_full_disk_is_called_one() {
        assert_eq!(disk(io::ErrorKind::StorageFull.into()), Refused::Space);
        assert_eq!(disk(io::ErrorKind::NotFound.into()), Refused::Download);
    }

    #[test]
    fn this_build_can_check_updates() {
        assert!(public_key(UPDATE_KEY).is_some());
    }
}

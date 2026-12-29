//! Compiles in which release of RMA this is and the public half of the key its
//! updates are signed with. Both live with the app, so a daemon and the app of
//! one release always agree. `RMA_RELEASE` and `RMA_UPDATE_KEY` win over them.

use std::path::{Path, PathBuf};
use std::{env, fs};

fn main() {
    let repo =
        PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default()).join("../../..");
    let release = given("RMA_RELEASE")
        .or_else(|| text_of(&repo.join("package.json"), "version"))
        .unwrap_or_else(|| env::var("CARGO_PKG_VERSION").unwrap_or_default());
    let key = given("RMA_UPDATE_KEY")
        .or_else(|| text_of(&repo.join("src-tauri/tauri.conf.json"), "pubkey"))
        .unwrap_or_default();
    println!("cargo:rustc-env=RMA_RELEASE={release}");
    println!("cargo:rustc-env=RMA_UPDATE_KEY={key}");
    println!("cargo:rerun-if-changed=build.rs");
}

fn given(name: &str) -> Option<String> {
    println!("cargo:rerun-if-env-changed={name}");
    env::var(name).ok().filter(|value| !value.trim().is_empty())
}

/// The first `"key": "text"` in a JSON file, or nothing where the daemon is
/// built without the rest of the repository.
fn text_of(file: &Path, key: &str) -> Option<String> {
    let json = fs::read_to_string(file).ok()?;
    println!("cargo:rerun-if-changed={}", file.display());
    let (_, rest) = json.split_once(&format!("\"{key}\""))?;
    let rest = rest.trim_start().strip_prefix(':')?.trim_start();
    let (value, _) = rest.strip_prefix('"')?.split_once('"')?;
    Some(value.to_string())
}

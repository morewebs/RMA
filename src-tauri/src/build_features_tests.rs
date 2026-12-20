//! The feature manifest rules `build.rs` applies, against the test-only
//! fixtures `check-tab-acl.mjs --self-test` also uses, and against broken
//! manifests written to a scratch folder.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::build_features::{read, valid_command, valid_id};

const SHELL: &[&str] = &["daemon_info", "browser_open"];

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../scripts/fixtures/shell-features/features")
}

/// A fresh folder holding the given manifests, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn with(files: &[(&str, &str)]) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "rma-shell-features-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("scratch folder");
        for (name, body) in files {
            fs::write(dir.join(name), body).expect("scratch manifest");
        }
        Self(dir)
    }

    fn read(&self) -> Result<Vec<crate::build_features::FeatureManifest>, String> {
        read(&self.0, SHELL)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn error(files: &[(&str, &str)]) -> String {
    Scratch::with(files)
        .read()
        .expect_err("the manifest should be refused")
}

#[test]
fn fixtures_read_in_file_order_with_every_field() {
    let manifests = read(&fixtures(), SHELL).expect("the fixtures read cleanly");
    let seen: Vec<(&str, &str, Vec<&str>)> = manifests
        .iter()
        .map(|m| {
            (
                m.id.as_str(),
                m.platform.as_str(),
                m.commands.iter().map(String::as_str).collect(),
            )
        })
        .collect();
    assert_eq!(
        seen,
        vec![
            ("sample-all", "all", vec!["sample_all_ping"]),
            ("sample-phone", "mobile", vec!["sample_phone_ping"]),
            ("sample", "desktop", vec!["sample_ping", "sample_echo"]),
        ]
    );
}

#[test]
fn the_shell_folder_reads_cleanly() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("features");
    read(&dir, &[]).expect("src-tauri/features reads cleanly");
}

#[test]
fn a_missing_folder_is_no_features() {
    let dir = std::env::temp_dir().join("rma-shell-features-none-here");
    assert_eq!(read(&dir, SHELL), Ok(Vec::new()));
}

#[test]
fn files_that_are_not_json_are_ignored() {
    let scratch = Scratch::with(&[
        ("README.md", "notes"),
        (
            "pulse.json",
            r#"{"commands":["pulse_open"],"platform":"desktop"}"#,
        ),
    ]);
    let manifests = scratch.read().expect("reads");
    assert_eq!(manifests.len(), 1);
    assert_eq!(manifests[0].id, "pulse");
}

#[test]
fn a_byte_order_mark_is_not_part_of_the_json() {
    let scratch = Scratch::with(&[(
        "pulse.json",
        "\u{feff}{\"commands\":[\"pulse_open\"],\"platform\":\"all\"}",
    )]);
    let manifests = scratch.read().expect("reads");
    assert_eq!(manifests[0].platform, "all");
}

#[test]
fn a_command_the_shell_declares_is_refused() {
    let err = error(&[(
        "pulse.json",
        r#"{"commands":["daemon_info"],"platform":"desktop"}"#,
    )]);
    assert!(err.contains("already in build.rs COMMANDS"), "{err}");
}

#[test]
fn a_command_two_features_declare_is_refused() {
    let err = error(&[
        (
            "alpha.json",
            r#"{"commands":["shared_open"],"platform":"desktop"}"#,
        ),
        (
            "beta.json",
            r#"{"commands":["shared_open"],"platform":"all"}"#,
        ),
    ]);
    assert!(
        err.contains("already declared by features/alpha.json"),
        "{err}"
    );
}

#[test]
fn a_command_listed_twice_is_refused() {
    let err = error(&[(
        "pulse.json",
        r#"{"commands":["pulse_open","pulse_open"],"platform":"desktop"}"#,
    )]);
    assert!(err.contains("twice"), "{err}");
}

#[test]
fn a_bad_shape_is_refused_with_the_reason() {
    let cases: &[(&str, &str, &str)] = &[
        ("pulse.json", "not json", "does not parse"),
        ("pulse.json", "[]", "is not an object"),
        (
            "pulse.json",
            r#"{"platform":"desktop"}"#,
            "needs a \"commands\" list",
        ),
        (
            "pulse.json",
            r#"{"commands":[],"platform":"desktop"}"#,
            "lists no command",
        ),
        (
            "pulse.json",
            r#"{"commands":[7],"platform":"desktop"}"#,
            "is not a string",
        ),
        (
            "pulse.json",
            r#"{"commands":["PulseOpen"],"platform":"desktop"}"#,
            "is not a command name",
        ),
        (
            "pulse.json",
            r#"{"commands":["pulse_open"]}"#,
            "needs a \"platform\"",
        ),
        (
            "pulse.json",
            r#"{"commands":["pulse_open"],"platform":"web"}"#,
            "is not one of",
        ),
        (
            "pulse.json",
            r#"{"commands":["pulse_open"],"platform":"desktop","command":["x"]}"#,
            "unknown key \"command\"",
        ),
        (
            "Pulse.json",
            r#"{"commands":["pulse_open"],"platform":"desktop"}"#,
            "is not a feature id",
        ),
    ];
    for (name, body, wanted) in cases {
        let err = error(&[(name, body)]);
        assert!(err.contains(wanted), "{body}: {err}");
    }
}

#[test]
fn ids_and_command_names() {
    for id in ["pulse", "pulse-2", "voice-notes"] {
        assert!(valid_id(id), "{id}");
    }
    for id in [
        "", "Pulse", "2pulse", "-pulse", "pulse-", "pulse--x", "pulse_x",
    ] {
        assert!(!valid_id(id), "{id}");
    }
    for name in ["pulse_open", "pulse2_open"] {
        assert!(valid_command(name), "{name}");
    }
    for name in ["", "Pulse", "_pulse", "pulse_", "pulse__open", "pulse-open"] {
        assert!(!valid_command(name), "{name}");
    }
}

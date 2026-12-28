use super::*;
use crate::bots::secrets::{FileSecretStore, SecretRedactor};
use crate::features::HubParts;

fn apps(dir: &std::path::Path) -> Apps {
    Apps::open(FeatureContext::new(
        REGISTRATION.id,
        &HubParts {
            data_dir: dir.to_path_buf(),
            secrets: Arc::new(FileSecretStore::in_data_dir(dir)),
            redactor: Arc::new(SecretRedactor::new()),
            notify: Arc::new(|_, _| {}),
        },
    ))
}

fn ids(list: &[&str]) -> Vec<String> {
    list.iter().map(ToString::to_string).collect()
}

fn allow(granted: &[&str]) -> Decision {
    Decision::Allowed {
        granted: ids(granted),
    }
}

#[test]
fn an_app_waits_until_it_is_allowed_and_the_answer_survives_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let first = apps(dir.path());
    let asked = ids(&["chats:create", "chats:read", "made:up"]);
    let app = first.ask("claude-code", &asked, 1).ok().unwrap();
    assert_eq!(app.state, Standing::Waiting);
    assert_eq!(app.asked, ids(&["chats:read", "chats:create"]));
    assert!(app.granted.is_empty());

    first
        .decide(&app.id, allow(&["chats:read"]))
        .ok()
        .expect("allowed");
    let again = apps(dir.path());
    let app = again.ask("claude-code", &asked, 2).ok().unwrap();
    assert_eq!(app.state, Standing::Allowed);
    assert_eq!(app.granted, ids(&["chats:read"]));
    // Another app gets nothing of it.
    let other = again.ask("cursor", &asked, 2).ok().unwrap();
    assert_eq!(other.state, Standing::Waiting);
}

#[test]
fn a_setup_that_asks_for_more_gets_no_more_by_itself() {
    let dir = tempfile::tempdir().unwrap();
    let apps = apps(dir.path());
    let app = apps.ask("codex", &ids(&["chats:read"]), 1).ok().unwrap();
    assert_eq!(
        apps.decide(&app.id, allow(&["chats:read", "cli:write"]))
            .err()
            .unwrap()
            .1,
        "not_asked"
    );
    apps.decide(&app.id, allow(&["chats:read"])).ok().unwrap();
    let app = apps.ask("codex", &ids(&["cli:write"]), 2).ok().unwrap();
    assert_eq!(app.asked, ids(&["chats:read", "cli:write"]));
    assert_eq!(app.granted, ids(&["chats:read"]));
}

#[test]
fn refusing_and_removing_take_everything_back() {
    let dir = tempfile::tempdir().unwrap();
    let apps = apps(dir.path());
    let asked = ids(&["chats:read"]);
    let app = apps.ask("codex", &asked, 1).ok().unwrap();
    assert_eq!(
        apps.decide(&app.id, allow(&[])).err().unwrap().1,
        "nothing_granted"
    );
    apps.decide(&app.id, allow(&["chats:read"])).ok().unwrap();
    let app = apps.decide(&app.id, Decision::Refused).ok().unwrap();
    assert!(app.granted.is_empty());
    // It is not asked about again until it is removed.
    assert_eq!(
        apps.ask("codex", &asked, 2).ok().unwrap().state,
        Standing::Refused
    );
    apps.remove(&app.id).ok().unwrap();
    assert_eq!(
        apps.ask("codex", &asked, 3).ok().unwrap().state,
        Standing::Waiting
    );
    assert_eq!(apps.remove(&app.id).err().unwrap().1, "not_found");
}

#[test]
fn a_flood_of_names_pushes_out_only_the_ones_that_wait() {
    let dir = tempfile::tempdir().unwrap();
    let apps = apps(dir.path());
    let asked = ids(&["chats:read"]);
    let kept = apps.ask("kept", &asked, 0).ok().unwrap();
    apps.decide(&kept.id, allow(&["chats:read"])).ok().unwrap();
    for n in 0..(APPS_MOST as i64 + 5) {
        apps.ask(&format!("app {n}"), &asked, n + 1).ok().unwrap();
    }
    assert_eq!(apps.list().len(), APPS_MOST);
    assert_eq!(
        apps.ask("kept", &asked, 1).ok().unwrap().state,
        Standing::Allowed
    );
}

#[test]
fn a_name_is_one_plain_short_line() {
    assert_eq!(shown_name("  claude\n code "), "claude code");
    assert_eq!(shown_name("a\u{202e}b\u{200b}c\u{7}"), "abc");
    assert_eq!(shown_name(" \u{200b} "), UNNAMED);
    assert_eq!(shown_name(&"x".repeat(500)).chars().count(), NAME_MOST);
}

#[test]
fn every_permission_has_words_and_an_id_of_its_own() {
    let mut seen = std::collections::HashSet::new();
    for (id, label) in PERMISSIONS {
        assert!(seen.insert(id), "{id} twice");
        assert!(!label.is_empty() && !label.to_lowercase().contains("harness"));
    }
}

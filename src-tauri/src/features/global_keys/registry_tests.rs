use super::*;

#[derive(Default)]
struct DesktopFixture {
    held: HashSet<Shortcut>,
    taken: Option<Shortcut>,
    fail_release: bool,
    calls: Vec<(bool, Shortcut)>,
}
impl Backend for DesktopFixture {
    fn register(&mut self, key: Shortcut) -> Result<(), String> {
        self.calls.push((true, key));
        if Some(key) == self.taken {
            return Err("fixture: shortcut is in use".into());
        }
        assert!(self.held.insert(key));
        Ok(())
    }
    fn unregister(&mut self, key: Shortcut) -> Result<(), String> {
        self.calls.push((false, key));
        if self.fail_release {
            return Err("fixture: release failed".into());
        }
        assert!(self.held.remove(&key));
        Ok(())
    }
}

fn binding(keys: &str, enabled: bool) -> Binding {
    Binding {
        keys: Some(keys.into()),
        enabled,
    }
}

#[test]
fn no_handlers_and_no_defaults_never_register() {
    let mut desktop = DesktopFixture::default();
    let mut registry = Registry::default();
    let saved = Bindings::from([("fixture".into(), binding("Ctrl+Shift+K", true))]);
    registry.apply(&mut desktop, &saved, &[], &HashSet::new(), false);
    assert!(desktop.calls.is_empty());
    registry.apply(
        &mut desktop,
        &Bindings::new(),
        &["fixture".into()],
        &HashSet::new(),
        false,
    );
    assert!(desktop.calls.is_empty());
    assert_eq!(registry.rows[0].status, Status::Unbound);
}

#[test]
fn aliases_conflict_and_a_disabled_action_claims_nothing() {
    let mut desktop = DesktopFixture::default();
    let mut registry = Registry::default();
    let ids = [String::from("first"), String::from("second")];
    let first = binding("ctrl+shift+K", false);
    let mut saved = Bindings::from([
        (ids[0].clone(), first),
        (ids[1].clone(), binding("CONTROL+Shift+KeyK", true)),
    ]);
    let key = parse("Ctrl+Shift+K").unwrap();
    registry.apply(&mut desktop, &saved, &ids, &HashSet::new(), false);
    assert_eq!(registry.action(key), Some("second"));
    saved.get_mut("first").unwrap().enabled = true;
    registry.apply(&mut desktop, &saved, &ids, &HashSet::new(), false);
    assert_eq!(registry.rows[1].status, Status::Duplicate);
    assert_eq!(registry.action(key), Some("first"));
    assert_eq!(desktop.calls, [(true, key)]);
    registry.apply(&mut desktop, &saved, &ids, &HashSet::from([key]), false);
    assert_eq!(registry.rows[0].status, Status::InApp);
    assert_eq!(registry.action(key), None);
    assert!(!desktop.held.contains(&key));
}

#[test]
fn rebinding_releases_the_old_key_and_surfaces_os_refusal() {
    let mut desktop = DesktopFixture::default();
    let mut registry = Registry::default();
    let ids = ["fixture".into()];
    let first = parse("Ctrl+Shift+K").unwrap();
    let second = parse("Ctrl+Shift+J").unwrap();
    let mut saved = Bindings::from([("fixture".into(), binding("Ctrl+Shift+K", true))]);
    registry.apply(&mut desktop, &saved, &ids, &HashSet::new(), false);
    desktop.taken = Some(second);
    saved.insert("fixture".into(), binding("Ctrl+Shift+J", true));
    registry.apply(&mut desktop, &saved, &ids, &HashSet::new(), false);
    assert_eq!(
        desktop.calls,
        [(true, first), (false, first), (true, second)]
    );
    assert_eq!(registry.action(first), None);
    assert_eq!(registry.action(second), None);
    assert_eq!(registry.rows[0].status, Status::OsRefused);
    assert_eq!(
        registry.rows[0].detail.as_deref(),
        Some("fixture: shortcut is in use")
    );
}

#[test]
fn pause_suppresses_dispatch_even_when_the_os_cannot_release_then_retries() {
    let mut desktop = DesktopFixture::default();
    let mut registry = Registry::default();
    let ids = ["fixture".into()];
    let key = parse("Ctrl+Shift+K").unwrap();
    let saved = Bindings::from([("fixture".into(), binding("Ctrl+Shift+K", true))]);
    registry.apply(&mut desktop, &saved, &ids, &HashSet::new(), false);
    desktop.fail_release = true;
    registry.apply(&mut desktop, &saved, &ids, &HashSet::new(), true);
    assert_eq!(registry.rows[0].status, Status::Suspended);
    assert_eq!(registry.release_errors, ["fixture: release failed"]);
    assert_eq!(registry.action(key), None);
    desktop.fail_release = false;
    registry.apply(&mut desktop, &saved, &ids, &HashSet::new(), true);
    assert!(desktop.held.is_empty());
    registry.apply(&mut desktop, &saved, &ids, &HashSet::new(), false);
    assert_eq!(registry.action(key), Some("fixture"));
}

#[test]
fn plain_keys_and_platform_shorthand_cannot_become_global() {
    for keys in ["K", "Shift+K", "Esc", "Mod+K", "Ctrl+Alt+", "Ctrl+K+J"] {
        assert!(parse(keys).is_err(), "{keys}");
    }
    assert!(parse("Alt+Left").is_ok());
    assert!(parse("Ctrl+Shift+K").is_ok());
}

#[test]
fn standard_save_requires_explicit_enabled_field() {
    let no_opt_in: Bindings =
        serde_json::from_str(r#"{"fixture":{"keys":"Ctrl+Shift+K"}}"#).unwrap();
    assert!(!no_opt_in["fixture"].enabled);
}

#[cfg(windows)]
#[test]
fn windows_reserved_shortcuts_are_not_sent_to_the_os() {
    let mut desktop = DesktopFixture::default();
    let mut registry = Registry::default();
    let ids = ["fixture".into()];
    for keys in ["Ctrl+Alt+Delete", "Alt+Tab", "Super+L", "Ctrl+F12"] {
        let saved = Bindings::from([("fixture".into(), binding(keys, true))]);
        registry.apply(&mut desktop, &saved, &ids, &HashSet::new(), false);
        assert_eq!(registry.rows[0].status, Status::Reserved, "{keys}");
    }
    assert!(desktop.calls.is_empty());
}

#[test]
fn a_key_with_failed_release_is_not_treated_as_known_active_on_resume() {
    let key = parse("Ctrl+Shift+K").unwrap();
    let mut desktop = DesktopFixture::default();
    let mut registry = Registry::default();
    let ids = ["fixture".into()];
    let saved = Bindings::from([("fixture".into(), binding("Ctrl+Shift+K", true))]);
    registry.apply(&mut desktop, &saved, &ids, &HashSet::new(), false);
    desktop.fail_release = true;
    registry.apply(&mut desktop, &saved, &ids, &HashSet::new(), true);
    registry.apply(&mut desktop, &saved, &ids, &HashSet::new(), false);
    assert_eq!(registry.rows[0].status, Status::OsRefused);
    assert_eq!(registry.action(key), None);
    desktop.fail_release = false;
    registry.apply(&mut desktop, &saved, &ids, &HashSet::new(), false);
    assert_eq!(registry.rows[0].status, Status::Active);
    assert_eq!(registry.action(key), Some("fixture"));
}

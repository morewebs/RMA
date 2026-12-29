//! What a person does to a computer through RMA, for its audit log.

use axum::extract::Extension;
use openremote_bots::{AuditEvent, CredentialKind, InitiatorKind};

use crate::app::App;
use crate::host::PeerOrigin;

/// Who asks: another of the owner's devices, or the console here.
pub(super) type Origin = Option<Extension<PeerOrigin>>;

/// The asking device's id, or none for the console here.
pub(super) fn device(origin: &Origin) -> Option<String> {
    origin
        .as_ref()
        .map(|Extension(origin)| origin.0.device_id.to_string())
}

pub(super) fn note(
    app: &App,
    device: Option<&str>,
    surface: &str,
    action: &str,
    target: &str,
    outcome: &str,
) {
    let _ = app.bots.policy.record_audit(&AuditEvent {
        id: format!("aud-{}", uuid::Uuid::new_v4().simple()),
        timestamp_ms: openremote_bots::now_ms(),
        outcome: outcome.into(),
        dry_run: false,
        actor_id: device.unwrap_or("console").into(),
        bot_id: None,
        session_id: None,
        run_id: None,
        initiator_kind: InitiatorKind::Person,
        initiator_id: None,
        credential_kind: if device.is_some() {
            CredentialKind::PeerMesh
        } else {
            CredentialKind::Session
        },
        surface: surface.into(),
        action: format!("{surface}.{action}"),
        target_summary: target.into(),
        matched_rule_id: None,
    });
}

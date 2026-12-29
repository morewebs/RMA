//! The machine's end of a site: what another of the owner's devices reaches
//! here, and how its bytes go to and fro.

use std::collections::HashMap;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use futures_util::future::select_ok;
use openremote_cloud::PeerContext;
use openremote_cloud::channel::Channel;
use openremote_core::DeviceId;
use serde_json::{Value, json};
use tokio::net::TcpStream;

use super::door::carry;
use crate::app::App;
use crate::features::audit;

/// Something that listens on loopback answers at once.
const REACH: Duration = Duration::from_secs(5);
/// A page is many connections. One line of the audit log stands for those of
/// one device to one port until it has been away this long.
const SAME_VISIT: Duration = Duration::from_secs(30 * 60);

/// Who looked at which port, and when last.
#[derive(Default)]
pub(crate) struct Visits(Mutex<HashMap<(DeviceId, u16), Instant>>);

impl Visits {
    /// Whether this connection begins a new visit.
    pub(super) fn begins(&self, device: DeviceId, port: u16, now: Instant) -> bool {
        let mut seen = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        seen.retain(|_, last| now.duration_since(*last) < SAME_VISIT);
        seen.insert((device, port), now).is_none()
    }
}

/// Whether `port` is RMA's own: its API, or a site of another machine that is
/// open here.
pub(super) fn is_rma(app: &App, port: u16) -> bool {
    app.port.get() == Some(&port) || app.sites.listens_on(port)
}

/// Connects a device's channel to the port it asks for.
pub(crate) fn serve(app: &Arc<App>, peer: &PeerContext, header: &Value, channel: Channel) {
    let refused = |code: &str, why: &str| json!({"code": code, "error": why});
    if let Some((_, said)) = crate::http::not_driven_by(app, Some(&peer.device_id)) {
        let why = said["error"].as_str().unwrap_or_default();
        let _ = channel.sender.head(&refused("refused", why));
        return;
    }
    let port = header["port"].as_u64().and_then(|p| u16::try_from(p).ok());
    let Some(port) = port.filter(|port| *port != 0 && !is_rma(app, *port)) else {
        let _ = channel
            .sender
            .head(&refused("refused", "that port does not open from here"));
        return;
    };
    let visit = app.visits.begins(peer.device_id, port, Instant::now());
    let (app, device) = (Arc::downgrade(app), peer.device_id.to_string());
    tokio::spawn(async move {
        let reached = reach(port).await;
        if let Some(app) = app.upgrade().filter(|_| visit) {
            let outcome = if reached.is_some() {
                "allowed"
            } else {
                "failed"
            };
            let target = format!("localhost:{port}");
            audit::note(&app, Some(&device), "sites", "open", &target, outcome);
        }
        let mut channel = channel;
        let Some(stream) = reached else {
            let _ = channel
                .sender
                .head(&refused("silent", "nothing answers there"));
            return;
        };
        channel.sender.bulk();
        if channel.sender.head(&json!({"ok": true})).is_ok() {
            let (read, write) = stream.into_split();
            let _ = carry(read, write, channel.sender, channel.receiver).await;
        }
    });
}

/// Whichever of the two loopback addresses answers first: many dev servers
/// listen on one of them only.
async fn reach(port: u16) -> Option<TcpStream> {
    let at = |address: SocketAddr| Box::pin(TcpStream::connect(address));
    let both = select_ok([
        at((Ipv4Addr::LOCALHOST, port).into()),
        at((Ipv6Addr::LOCALHOST, port).into()),
    ]);
    let (stream, _) = tokio::time::timeout(REACH, both).await.ok()?.ok()?;
    let _ = stream.set_nodelay(true);
    Some(stream)
}

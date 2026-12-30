//! What setting up a machine needs of the user's account: a code for it to
//! join with, whether it is online, and its Apps.

use std::sync::Arc;
use std::time::Duration;

use futures_util::future::BoxFuture;
use openremote_cloud::rpc::Request;
use openremote_cloud::{Cloud, config};
use openremote_core::DeviceId;
use serde_json::{Value, json};
use uuid::Uuid;

const ASK: Duration = Duration::from_secs(30);
/// An App's own installer has ten minutes on the machine.
const INSTALL_APP: Duration = Duration::from_secs(11 * 60);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Seen {
    /// Not one of the account's devices.
    Unknown,
    Offline,
    Online,
}

pub(super) trait Account: Send + Sync {
    /// Signed in, and allowed to add a machine.
    fn may_add(&self) -> bool;
    /// A code that adds one machine, once.
    fn code(&self, platform: &'static str) -> BoxFuture<'_, Result<String, String>>;
    /// Where the installers are, and what they need to know to join here.
    fn installer(&self) -> Installer;
    fn seen(&self, device: DeviceId) -> Seen;
    /// Installs one App on the machine, unless it is there.
    fn install<'a>(&'a self, device: DeviceId, app: &'a str) -> BoxFuture<'a, Result<(), String>>;
}

pub(super) struct Installer {
    /// The folder of `install.sh` and `install.ps1`.
    pub from: String,
    pub environment: Vec<(&'static str, String)>,
}

pub(super) struct Mine(pub Arc<Cloud>);

impl Mine {
    async fn ask(
        &self,
        device: DeviceId,
        method: &str,
        path: &str,
        body: Option<Value>,
        limit: Duration,
    ) -> Result<Value, String> {
        let mesh = self.0.mesh().ok_or("this computer is offline")?;
        let request = Request {
            method: method.into(),
            path: path.into(),
            content_type: body.is_some().then(|| "application/json".into()),
            body: body
                .map(|body| body.to_string().into_bytes())
                .unwrap_or_default(),
        };
        let answer = mesh
            .request(device, request, limit)
            .await
            .map_err(|e| e.to_string())?;
        let said: Value = serde_json::from_slice(&answer.body).unwrap_or(Value::Null);
        if (200..300).contains(&answer.status) {
            return Ok(said);
        }
        let why = said["error"].as_str().map(str::to_string);
        Err(why.unwrap_or_else(|| format!("it answered {}", answer.status)))
    }
}

impl Account for Mine {
    fn may_add(&self) -> bool {
        self.0.can_manage_account()
    }

    fn code(&self, platform: &'static str) -> BoxFuture<'_, Result<String, String>> {
        Box::pin(async move {
            let token = self.0.account_token().await.map_err(|e| e.to_string())?;
            let me = self.0.device_id().map(|id| id.to_string());
            let body = json!({ "platform": platform, "created_by_device": me });
            let made = self.0.registry().create_enrollment(&token, &body).await;
            let made = made.map_err(|e| e.to_string())?;
            let code = made["code"].as_str().filter(|code| {
                let plain = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'-';
                !code.is_empty() && code.bytes().all(plain)
            });
            code.map(str::to_string)
                .ok_or_else(|| "RMA Cloud gave no code to join with".into())
        })
    }

    fn installer(&self) -> Installer {
        let used = self.0.config();
        let mut environment = Vec::new();
        if used.api_base != config::DEFAULT_API {
            environment.push(("OPENREMOTE_CLOUD_API", used.api_base.clone()));
            environment.push(("OPENREMOTE_AUTH_ISSUER", used.auth_issuer.clone()));
        }
        // Where this computer was told to look, the other one looks too.
        let told = |name| std::env::var(name).ok().filter(|said| !said.is_empty());
        let from = told("OPENREMOTE_INSTALLERS");
        for (name, said) in [
            ("OPENREMOTE_INSTALLERS", from.clone()),
            ("OPENREMOTE_RELEASES", told("OPENREMOTE_RELEASES")),
        ] {
            environment.extend(said.map(|said| (name, said)));
        }
        Installer {
            from: from.unwrap_or_else(|| "https://rma.sh".into()),
            environment,
        }
    }

    fn seen(&self, device: DeviceId) -> Seen {
        let Some(mesh) = self.0.mesh() else {
            return Seen::Offline;
        };
        match mesh.peer(device) {
            Some(peer) if peer.online => Seen::Online,
            Some(_) => Seen::Offline,
            None => {
                mesh.refresh_now();
                Seen::Unknown
            }
        }
    }

    fn install<'a>(&'a self, device: DeviceId, app: &'a str) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            let machines = self.ask(device, "GET", "/machines", None, ASK).await?;
            let machine = machines
                .as_array()
                .into_iter()
                .flatten()
                .find(|view| view["machine"]["this_machine"] == true)
                .ok_or("it did not say which Apps it has")?;
            let has = machine["harnesses"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|found| found["id"] == app && found["available"] == true);
            let id = machine["machine"]["id"].as_str().unwrap_or_default();
            if has {
                return Ok(());
            }
            let body = json!({ "request_id": Uuid::new_v4().to_string(), "harness": app });
            let path = format!("/machines/{id}/harnesses");
            self.ask(device, "POST", &path, Some(body), INSTALL_APP)
                .await
                .map(|_| ())
        })
    }
}

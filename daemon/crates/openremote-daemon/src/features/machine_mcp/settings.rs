//! The switch and what goes with it, in `features/machine-mcp/settings.json`.

use std::path::PathBuf;

use openremote_machine::Access;
use serde::{Deserialize, Serialize};

use crate::features::FeatureContext;

const FILE: &str = "settings.json";

/// This computer's hosted link.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Endpoint {
    pub id: String,
    pub path: String,
    pub url: String,
    /// The account it was made in. Another account signing in on this
    /// computer finds the switch off.
    pub account: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "everything")]
    pub access: Access,
    #[serde(default)]
    pub start_in: Option<PathBuf>,
    #[serde(default)]
    pub endpoint: Option<Endpoint>,
    /// Links given up here that the gateway has not confirmed deleting. They
    /// go before another is made, or it would hand the old one back.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub retired: Vec<String>,
}

fn everything() -> Access {
    Access::Full
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: false,
            access: everything(),
            start_in: None,
            endpoint: None,
            retired: Vec::new(),
        }
    }
}

impl Settings {
    /// What the file says. One that cannot be read means off.
    pub fn load(ctx: &FeatureContext) -> Self {
        match ctx.read(FILE) {
            Ok(None) => Self::default(),
            Ok(Some(raw)) => serde_json::from_slice(&raw).unwrap_or_else(|e| {
                crate::shutdown::note(&format!(
                    "warning: Machine MCP is off: its settings could not be read: {e}"
                ));
                Self::default()
            }),
            Err(e) => {
                crate::shutdown::note(&format!(
                    "warning: Machine MCP is off: its settings could not be read: {e}"
                ));
                Self::default()
            }
        }
    }

    pub fn save(&self, ctx: &FeatureContext) -> std::io::Result<()> {
        let json = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        ctx.write_private(FILE, &json)
    }
}

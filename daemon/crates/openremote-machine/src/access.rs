use serde::{Deserialize, Serialize};

/// What agents may do on this computer. Each level includes the ones before.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    /// Look at files.
    Read,
    /// Also create and change files.
    Edit,
    /// Also run commands, which can do anything the user's account can.
    Full,
}

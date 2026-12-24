//! What fills an App's context, counted by the App itself. Only an App
//! that reports it has one; nothing here is estimated.

use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ContextUsage {
    /// Tokens in use, and the size at which the App runs out of room.
    pub used: u64,
    pub window: u64,
    pub parts: Vec<ContextPart>,
    pub auto_compact: Option<AutoCompact>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ContextPart {
    /// The App's stable word for the part, when it has one.
    pub id: String,
    pub name: String,
    pub tokens: u64,
    pub kind: PartKind,
    /// What the part is made of, largest first. Names and sizes only.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<ContextItem>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PartKind {
    /// In the context now.
    Used,
    /// Known to the App and left out until it is needed.
    Deferred,
    /// Kept free so the App has room to summarize.
    Buffer,
    Free,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ContextItem {
    pub name: String,
    pub tokens: u64,
    /// How many things the row adds up, for a group.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub count: Option<usize>,
}

/// When the App summarizes the conversation on its own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AutoCompact {
    pub enabled: bool,
    /// The size someone chose, or `None` when the App picks it.
    pub chosen: Option<u64>,
    /// Whether the choice is the user's to make here.
    pub can_change: bool,
}

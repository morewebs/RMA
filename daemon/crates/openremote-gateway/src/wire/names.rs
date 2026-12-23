use std::collections::HashMap;

/// The longest tool name OpenAI's formats take. Messages allows 128.
const LONGEST: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolKind {
    Function,
    /// A Responses tool whose input is free text instead of JSON.
    Custom,
}

/// A tool as the App knows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolName {
    pub namespace: Option<String>,
    pub name: String,
    pub kind: ToolKind,
}

/// Tool names as sent to the server, and the way back. The same name always
/// becomes the same short one, so a conversation's prefix stays cacheable.
#[derive(Clone, Debug, Default)]
pub struct ToolNames {
    sent: HashMap<(Option<String>, String), String>,
    known: HashMap<String, ToolName>,
}

impl ToolNames {
    pub(super) fn add(&mut self, namespace: Option<&str>, name: &str, kind: ToolKind) -> String {
        let key = (namespace.map(str::to_owned), name.to_owned());
        if let Some(sent) = self.sent.get(&key) {
            return sent.clone();
        }
        let full = match namespace {
            Some(space) if space.ends_with("__") => format!("{space}{name}"),
            Some(space) => format!("{space}__{name}"),
            None => name.to_owned(),
        };
        let mut sent = if allowed(&full) {
            full.clone()
        } else {
            shorten(&full, 0)
        };
        let mut salt = 1;
        while self.known.contains_key(&sent) {
            sent = shorten(&full, salt);
            salt += 1;
        }
        self.known.insert(
            sent.clone(),
            ToolName {
                namespace: key.0.clone(),
                name: name.to_owned(),
                kind,
            },
        );
        self.sent.insert(key, sent.clone());
        sent
    }

    /// The App's tool behind a name the server used.
    pub fn original(&self, sent: &str) -> ToolName {
        self.known.get(sent).cloned().unwrap_or_else(|| ToolName {
            namespace: None,
            name: sent.to_owned(),
            kind: ToolKind::Function,
        })
    }
}

fn plain(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

fn allowed(name: &str) -> bool {
    !name.is_empty() && name.len() <= LONGEST && name.chars().all(plain)
}

fn shorten(name: &str, salt: u64) -> String {
    // FNV-1a: stable across releases, which the standard hasher does not promise.
    let mut hash = 0xcbf2_9ce4_8422_2325_u64 ^ salt;
    for byte in name.bytes() {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    }
    let kept: String = name
        .chars()
        .map(|c| if plain(c) { c } else { '_' })
        .take(LONGEST - 13)
        .collect();
    format!("{kept}_{:012x}", hash & 0xffff_ffff_ffff)
}

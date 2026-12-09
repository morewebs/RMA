//! Unambiguous prefix and name resolution for chats, Cloud devices, local
//! machines, bots, projects, and automations.
//!
//! Full UUIDs/exact IDs resolve immediately without extra list round trips.
//! Short prefixes (>= 4 chars) or exact case-insensitive names resolve via the
//! daemon's list endpoint and fail loudly if ambiguous.

use serde_json::Value;
use uuid::Uuid;

use crate::client::{ClientError, DaemonClient};

/// Resolution failure with actionable disambiguation text.
#[derive(Debug, thiserror::Error)]
pub enum ResolveError {
    #[error(transparent)]
    Client(#[from] ClientError),
    #[error("{kind} '{query}' was not found")]
    NotFound { kind: &'static str, query: String },
    #[error("{kind} '{query}' is ambiguous; matches: {matches}")]
    Ambiguous {
        kind: &'static str,
        query: String,
        matches: String,
    },
}

/// Resolve a chat selector (full UUID, ID prefix, or exact title) to its UUID.
pub async fn resolve_chat_id(
    client: &DaemonClient,
    selector: &str,
) -> Result<String, ResolveError> {
    let trimmed = selector.trim();
    if Uuid::parse_str(trimmed).is_ok() {
        return Ok(trimmed.to_string());
    }
    let list = client.list_chats().await?;
    let rows = list.as_array().map(Vec::as_slice).unwrap_or(&[]);
    resolve_in_list("chat", trimmed, rows, &["id"], &["title"])
}

/// Resolve a Cloud device selector (`local`/`this`, UUID, ID prefix, or device
/// name). Returns `Ok(None)` when the caller explicitly requested the local
/// device (`local` / `this` / `this_device`).
pub async fn resolve_device_id(
    client: &DaemonClient,
    selector: &str,
) -> Result<Option<String>, ResolveError> {
    let trimmed = selector.trim();
    if trimmed.eq_ignore_ascii_case("local") || trimmed.eq_ignore_ascii_case("this") {
        return Ok(None);
    }
    let resp = client.list_cloud_devices().await?;
    let rows = resp
        .get("devices")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    // If the user passed a full UUID matching `this_device`, treat it as local.
    if let Some(local) = rows.iter().find(|r| {
        r.get("this_device").and_then(Value::as_bool) == Some(true)
            && (r
                .get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| id.eq_ignore_ascii_case(trimmed))
                || r.get("name")
                    .and_then(Value::as_str)
                    .is_some_and(|name| name.eq_ignore_ascii_case(trimmed)))
    }) {
        let _ = local;
        return Ok(None);
    }

    if Uuid::parse_str(trimmed).is_ok() {
        return Ok(Some(trimmed.to_string()));
    }
    resolve_in_list("device", trimmed, rows, &["id"], &["name"]).map(Some)
}

/// Resolve a local/SSH machine selector (UUID, ID prefix, or machine name).
pub async fn resolve_machine_id(
    client: &DaemonClient,
    selector: &str,
) -> Result<String, ResolveError> {
    let trimmed = selector.trim();
    if Uuid::parse_str(trimmed).is_ok() {
        return Ok(trimmed.to_string());
    }
    let list = client.list_machines().await?;
    let rows = list.as_array().map(Vec::as_slice).unwrap_or(&[]);
    resolve_in_list("machine", trimmed, rows, &["id"], &["name"])
}

/// Resolve a project selector (UUID, ID prefix, exact folder path, or basename).
pub async fn resolve_project_id(
    client: &DaemonClient,
    selector: &str,
) -> Result<String, ResolveError> {
    let trimmed = selector.trim();
    if Uuid::parse_str(trimmed).is_ok() {
        return Ok(trimmed.to_string());
    }
    let list = client.list_projects().await?;
    let rows = list.as_array().map(Vec::as_slice).unwrap_or(&[]);
    // First try standard ID prefix / name match.
    if let Ok(found) = resolve_in_list("project", trimmed, rows, &["id"], &["name"]) {
        return Ok(found);
    }
    // Fall back to matching against registered folder paths or folder basenames.
    let needle = trimmed.replace('\\', "/").to_ascii_lowercase();
    let mut matches = Vec::new();
    for row in rows {
        let Some(id) = row.get("id").and_then(Value::as_str) else {
            continue;
        };
        let folders = row
            .get("folders")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let matched = folders.iter().filter_map(Value::as_str).any(|folder| {
            let norm = folder.replace('\\', "/").to_ascii_lowercase();
            norm == needle
                || norm
                    .rsplit('/')
                    .next()
                    .is_some_and(|base| !base.is_empty() && base == needle)
        });
        if matched {
            matches.push(id.to_string());
        }
    }
    match matches.len() {
        0 => Err(ResolveError::NotFound {
            kind: "project",
            query: trimmed.to_string(),
        }),
        1 => Ok(matches.remove(0)),
        _ => Err(ResolveError::Ambiguous {
            kind: "project",
            query: trimmed.to_string(),
            matches: matches.join(", "),
        }),
    }
}

/// Resolve an automation rule selector (UUID, ID prefix, or exact rule name).
pub async fn resolve_automation_id(
    client: &DaemonClient,
    selector: &str,
) -> Result<String, ResolveError> {
    let trimmed = selector.trim();
    if Uuid::parse_str(trimmed).is_ok() {
        return Ok(trimmed.to_string());
    }
    let list = client.list_automations().await?;
    let rows = list.as_array().map(Vec::as_slice).unwrap_or(&[]);
    resolve_in_list("automation", trimmed, rows, &["id"], &["name"])
}

/// Resolve a bot selector (exact ID, `@handle`, handle, ID prefix, or exact name).
pub async fn resolve_bot_id(client: &DaemonClient, selector: &str) -> Result<String, ResolveError> {
    let trimmed = selector.trim();
    let clean_handle = trimmed.strip_prefix('@').unwrap_or(trimmed);
    let resp = client.list_bots(false).await?;
    let rows = resp
        .get("bots")
        .and_then(Value::as_array)
        .or_else(|| resp.as_array())
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    resolve_in_list("bot", clean_handle, rows, &["id"], &["handle", "name"])
}

/// Pure matcher used by all entity resolvers:
/// 1. Exact ID match (case-insensitive)
/// 2. Unique ID prefix match (minimum 4 chars)
/// 3. Exact case-insensitive match on any name/handle field
pub fn resolve_in_list(
    kind: &'static str,
    query: &str,
    rows: &[Value],
    id_fields: &[&str],
    name_fields: &[&str],
) -> Result<String, ResolveError> {
    let q = query.trim();
    let q_lower = q.to_ascii_lowercase();

    // 1. Exact ID match.
    for row in rows {
        if let Some(id) = first_str(row, id_fields) {
            if id.eq_ignore_ascii_case(q) {
                return Ok(id.to_string());
            }
        }
    }

    // 2. ID prefix match (>= 4 chars to prevent accidental single-letter matches).
    if q_lower.len() >= 4 {
        let prefix_hits: Vec<String> = rows
            .iter()
            .filter_map(|row| first_str(row, id_fields))
            .filter(|id| id.to_ascii_lowercase().starts_with(&q_lower))
            .map(String::from)
            .collect();
        match prefix_hits.len() {
            1 => return Ok(prefix_hits[0].clone()),
            n if n > 1 => {
                return Err(ResolveError::Ambiguous {
                    kind,
                    query: q.to_string(),
                    matches: prefix_hits.join(", "),
                });
            }
            _ => {}
        }
    }

    // 3. Exact case-insensitive name/title/handle match.
    let mut name_hits: Vec<String> = Vec::new();
    for row in rows {
        let Some(id) = first_str(row, id_fields) else {
            continue;
        };
        let matched = name_fields.iter().any(|field| {
            row.get(*field)
                .and_then(Value::as_str)
                .is_some_and(|val| val.trim().eq_ignore_ascii_case(q))
        });
        if matched {
            name_hits.push(id.to_string());
        }
    }
    match name_hits.len() {
        1 => Ok(name_hits.remove(0)),
        n if n > 1 => Err(ResolveError::Ambiguous {
            kind,
            query: q.to_string(),
            matches: name_hits.join(", "),
        }),
        _ => Err(ResolveError::NotFound {
            kind,
            query: q.to_string(),
        }),
    }
}

fn first_str<'a>(row: &'a Value, fields: &[&str]) -> Option<&'a str> {
    for field in fields {
        if let Some(val) = row.get(*field).and_then(Value::as_str) {
            if !val.trim().is_empty() {
                return Some(val);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn resolves_exact_id_prefix_name_and_rejects_ambiguity() {
        let rows = vec![
            json!({"id": "1111aaaa-0000-0000-0000-000000000001", "title": "Build CLI"}),
            json!({"id": "1111bbbb-0000-0000-0000-000000000002", "title": "Fix Tests"}),
            json!({"id": "2222cccc-0000-0000-0000-000000000003", "title": "Fix Tests"}),
        ];

        assert_eq!(
            resolve_in_list("chat", "1111aaaa", &rows, &["id"], &["title"]).unwrap(),
            "1111aaaa-0000-0000-0000-000000000001"
        );
        assert_eq!(
            resolve_in_list("chat", "build cli", &rows, &["id"], &["title"]).unwrap(),
            "1111aaaa-0000-0000-0000-000000000001"
        );
        assert!(matches!(
            resolve_in_list("chat", "1111", &rows, &["id"], &["title"]).unwrap_err(),
            ResolveError::Ambiguous { .. }
        ));
        assert!(matches!(
            resolve_in_list("chat", "Fix Tests", &rows, &["id"], &["title"]).unwrap_err(),
            ResolveError::Ambiguous { .. }
        ));
        assert!(matches!(
            resolve_in_list("chat", "nope", &rows, &["id"], &["title"]).unwrap_err(),
            ResolveError::NotFound { .. }
        ));
    }
}

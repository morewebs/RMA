//! Fsynced, crash-safe JSONL write-ahead log for `request_id` receipts.
//!
//! Mobile and web clients reconnect across flaky networks and may retry a
//! prompt, stop, or close request. Recording each `request_id` on disk with
//! `sync_data()` before executing the mutation prevents double-submission and
//! surfaces interrupted work as `ReceiptStatus::Accepted` ("unknown") after a
//! crash instead of replaying it blindly.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use openremote_core::{Receipt, ReceiptStatus, SessionId, fsx};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Default receipt retention window (24 hours).
pub const DEFAULT_RECEIPT_TTL_MS: i64 = 24 * 60 * 60 * 1000;

/// Default maximum distinct receipts kept after compaction.
pub const DEFAULT_MAX_RECEIPTS: usize = 4_096;

/// Default WAL file size ceiling (4 MiB) before triggering compaction.
pub const DEFAULT_MAX_WAL_BYTES: u64 = 4 * 1024 * 1024;

/// Maximum length accepted for a client-supplied `request_id`.
pub const MAX_REQUEST_ID_LEN: usize = 128;

/// Maximum single WAL line size accepted during startup replay (2 MiB).
const MAX_WAL_LINE_BYTES: usize = 2 * 1024 * 1024;

/// Category of mutating daemon operation tracked by a receipt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MutationKind {
    Prompt,
    Stop,
    Close,
    Steer,
    DecisionAnswer,
    Other,
}

/// One receipt entry stored in the WAL, reusing `openremote_core::Receipt`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReceiptEntry {
    #[serde(flatten)]
    pub receipt: Receipt,
    pub kind: MutationKind,
    pub created_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payload_hash: Option<String>,
}

/// Outcome of calling `ReceiptStore::begin` with a client's `request_id`.
#[derive(Clone, Debug)]
pub enum ReceiptOutcome {
    /// Fresh request recorded durably as `Accepted`; caller executes mutation.
    Recorded(ReceiptEntry),
    /// Matching request was already seen; caller returns the stored state.
    Duplicate(ReceiptEntry),
    /// Same `request_id` arrived with a different kind, session, or payload hash.
    Conflict {
        existing: ReceiptEntry,
        reason: String,
    },
}

/// Retention and compaction bounds for `ReceiptStore`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReceiptPolicy {
    pub ttl_ms: i64,
    pub max_entries: usize,
    pub max_wal_bytes: u64,
}

impl Default for ReceiptPolicy {
    fn default() -> Self {
        Self {
            ttl_ms: DEFAULT_RECEIPT_TTL_MS,
            max_entries: DEFAULT_MAX_RECEIPTS,
            max_wal_bytes: DEFAULT_MAX_WAL_BYTES,
        }
    }
}

/// Startup replay report from `ReceiptStore::open`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReceiptRecovery {
    pub loaded_entries: usize,
    pub ignored_truncated_tail: bool,
    pub skipped_corrupt_lines: usize,
}

/// Errors produced by `ReceiptStore`.
#[derive(Debug, thiserror::Error)]
pub enum ReceiptError {
    #[error("invalid request_id: {0}")]
    InvalidRequestId(&'static str),
    #[error("receipt not found: {0}")]
    NotFound(String),
    #[error("receipt store io: {0}")]
    Io(#[from] std::io::Error),
    #[error("receipt serialization: {0}")]
    Json(#[from] serde_json::Error),
}

/// Append-only, fsynced JSONL receipt store with bounded compaction.
pub struct ReceiptStore {
    path: PathBuf,
    policy: ReceiptPolicy,
    entries: HashMap<String, ReceiptEntry>,
    /// Held as `Option` so `compact()` can close the handle before replacing
    /// the file on Windows, where renaming over an open handle is rejected.
    file: Option<File>,
    wal_bytes: u64,
    recovery: ReceiptRecovery,
}

impl ReceiptStore {
    /// Opens an existing WAL or creates a fresh owner-only file at `path`.
    ///
    /// A truncated final line left by a crash mid-append is discarded and the
    /// file is trimmed back to the last valid record boundary before returning.
    pub fn open(path: impl Into<PathBuf>, policy: ReceiptPolicy) -> Result<Self, ReceiptError> {
        let path = path.into();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fsx::create_private_dir(parent)?;
            }
        }

        let mut entries: HashMap<String, ReceiptEntry> = HashMap::new();
        let mut recovery = ReceiptRecovery::default();
        let mut truncate_to: Option<u64> = None;
        let mut needs_trailing_newline = false;

        if path.exists() {
            let mut reader = BufReader::new(File::open(&path)?);
            let mut offset: u64 = 0;
            let mut last_good_end: u64 = 0;
            let mut pending_bad: Option<u64> = None;
            let mut line = Vec::new();

            loop {
                line.clear();
                let n = read_bounded_line(&mut reader, &mut line, MAX_WAL_LINE_BYTES)?;
                if n == 0 {
                    break;
                }
                let line_start = offset;
                offset = offset.saturating_add(n as u64);

                let trimmed = trim_ascii_whitespace(&line);
                if trimmed.is_empty() {
                    if pending_bad.is_none() {
                        last_good_end = offset;
                        needs_trailing_newline = !line.ends_with(b"\n");
                    }
                    continue;
                }

                // A previous invalid line followed by another record is
                // mid-file corruption rather than an interrupted final append.
                if pending_bad.take().is_some() {
                    recovery.skipped_corrupt_lines += 1;
                }

                let ends_with_newline = line.ends_with(b"\n");
                match serde_json::from_slice::<ReceiptEntry>(trimmed) {
                    Ok(mut entry) => {
                        if let Some(prev) = entries.get(&entry.receipt.request_id) {
                            entry.created_at = prev.created_at.min(entry.created_at);
                        }
                        entries.insert(entry.receipt.request_id.clone(), entry);
                        last_good_end = offset;
                        needs_trailing_newline = !ends_with_newline;
                    }
                    Err(_) => {
                        pending_bad = Some(line_start);
                    }
                }
            }

            if pending_bad.is_some() {
                recovery.ignored_truncated_tail = true;
                truncate_to = Some(last_good_end);
                needs_trailing_newline = false;
            }
        }

        if let Some(new_len) = truncate_to {
            let file = OpenOptions::new().write(true).open(&path)?;
            file.set_len(new_len)?;
            file.sync_data()?;
        }

        let mut file = open_private_append(&path)?;
        if needs_trailing_newline {
            // Terminate a valid final record that lacked its trailing newline
            // so the next append never concatenates onto the same line.
            file.write_all(b"\n")?;
            file.sync_data()?;
        }
        let wal_bytes = file.metadata()?.len();
        recovery.loaded_entries = entries.len();

        Ok(Self {
            path,
            policy,
            entries,
            file: Some(file),
            wal_bytes,
            recovery,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn policy(&self) -> ReceiptPolicy {
        self.policy
    }

    pub fn recovery(&self) -> ReceiptRecovery {
        self.recovery
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn wal_bytes(&self) -> u64 {
        self.wal_bytes
    }

    pub fn get(&self, request_id: &str) -> Option<&ReceiptEntry> {
        self.entries.get(request_id)
    }

    /// Returns the receipt if present and not expired at `now_ms`.
    pub fn get_active(&self, request_id: &str, now_ms: i64) -> Option<&ReceiptEntry> {
        self.entries
            .get(request_id)
            .filter(|entry| !is_expired(entry, now_ms, self.policy.ttl_ms))
    }

    /// Records or advances a `Receipt` directly in the WAL with the same
    /// progression semantics as legacy `Store::record_receipt`: an `Accepted`
    /// entry may progress to `Completed`/`Failed`, while a terminal entry is
    /// immutable (`Ok(false)`).
    pub fn upsert_receipt(
        &mut self,
        receipt: Receipt,
        kind: MutationKind,
        now_ms: i64,
    ) -> Result<bool, ReceiptError> {
        validate_request_id(&receipt.request_id)?;
        let mut created_at = now_ms;
        let mut payload_hash = None;
        let mut effective_kind = kind;
        if let Some(existing) = self.entries.get(&receipt.request_id) {
            if !is_expired(existing, now_ms, self.policy.ttl_ms) {
                let progressable = existing.receipt.status == ReceiptStatus::Accepted
                    && receipt.status != ReceiptStatus::Accepted;
                if !progressable {
                    return Ok(false);
                }
                created_at = existing.created_at;
                payload_hash = existing.payload_hash.clone();
                effective_kind = existing.kind;
            }
        }
        let entry = ReceiptEntry {
            receipt,
            kind: effective_kind,
            created_at,
            payload_hash,
        };
        self.append_and_sync(&entry)?;
        self.entries.insert(entry.receipt.request_id.clone(), entry);
        self.maybe_compact(now_ms)?;
        Ok(true)
    }

    /// Returns receipts still in `ReceiptStatus::Accepted` (in-flight or
    /// interrupted across a daemon restart), sorted oldest-first.
    pub fn uncertain_entries(&self) -> Vec<&ReceiptEntry> {
        let mut list: Vec<&ReceiptEntry> = self
            .entries
            .values()
            .filter(|entry| entry.receipt.status == ReceiptStatus::Accepted)
            .collect();
        list.sort_unstable_by(|a, b| {
            a.created_at
                .cmp(&b.created_at)
                .then_with(|| a.receipt.request_id.cmp(&b.receipt.request_id))
        });
        list
    }

    /// Checks `request_id` for deduplication and, if new (or previously expired),
    /// durably appends an `Accepted` receipt before returning `Recorded`.
    pub fn begin(
        &mut self,
        request_id: &str,
        kind: MutationKind,
        session_id: Option<SessionId>,
        payload_hash: Option<String>,
        now_ms: i64,
    ) -> Result<ReceiptOutcome, ReceiptError> {
        validate_request_id(request_id)?;

        if let Some(existing) = self.entries.get(request_id) {
            if !is_expired(existing, now_ms, self.policy.ttl_ms) {
                if existing.kind != kind {
                    return Ok(ReceiptOutcome::Conflict {
                        existing: existing.clone(),
                        reason: "request_id already used for a different mutation kind".into(),
                    });
                }
                if existing.session_id() != session_id {
                    return Ok(ReceiptOutcome::Conflict {
                        existing: existing.clone(),
                        reason: "request_id already used for a different session".into(),
                    });
                }
                if existing.payload_hash.is_some()
                    && payload_hash.is_some()
                    && existing.payload_hash != payload_hash
                {
                    return Ok(ReceiptOutcome::Conflict {
                        existing: existing.clone(),
                        reason: "request_id reused with a different request payload".into(),
                    });
                }
                return Ok(ReceiptOutcome::Duplicate(existing.clone()));
            }
        }

        let entry = ReceiptEntry {
            receipt: Receipt {
                request_id: request_id.to_owned(),
                session_id,
                status: ReceiptStatus::Accepted,
                result: None,
                error: None,
                updated_at: now_ms,
            },
            kind,
            created_at: now_ms,
            payload_hash,
        };
        self.append_and_sync(&entry)?;
        self.entries.insert(request_id.to_owned(), entry.clone());
        self.maybe_compact(now_ms)?;
        Ok(ReceiptOutcome::Recorded(entry))
    }

    /// Marks a recorded receipt `Completed` and fsyncs the transition.
    pub fn complete(
        &mut self,
        request_id: &str,
        result: Option<serde_json::Value>,
        now_ms: i64,
    ) -> Result<ReceiptEntry, ReceiptError> {
        let mut entry = self
            .entries
            .get(request_id)
            .cloned()
            .ok_or_else(|| ReceiptError::NotFound(request_id.to_owned()))?;
        entry.receipt.status = ReceiptStatus::Completed;
        entry.receipt.result = result;
        entry.receipt.error = None;
        entry.receipt.updated_at = now_ms;
        self.append_and_sync(&entry)?;
        self.entries.insert(request_id.to_owned(), entry.clone());
        self.maybe_compact(now_ms)?;
        Ok(entry)
    }

    /// Marks a recorded receipt `Failed` and fsyncs the transition.
    pub fn fail(
        &mut self,
        request_id: &str,
        error: impl Into<String>,
        now_ms: i64,
    ) -> Result<ReceiptEntry, ReceiptError> {
        let mut entry = self
            .entries
            .get(request_id)
            .cloned()
            .ok_or_else(|| ReceiptError::NotFound(request_id.to_owned()))?;
        entry.receipt.status = ReceiptStatus::Failed;
        entry.receipt.result = None;
        entry.receipt.error = Some(error.into());
        entry.receipt.updated_at = now_ms;
        self.append_and_sync(&entry)?;
        self.entries.insert(request_id.to_owned(), entry.clone());
        self.maybe_compact(now_ms)?;
        Ok(entry)
    }

    /// Prunes expired receipts, trims to `policy.max_entries` (evicting oldest
    /// terminal records first), and rewrites the WAL atomically with fsync.
    /// Returns the number of dropped receipts.
    pub fn compact(&mut self, now_ms: i64) -> Result<usize, ReceiptError> {
        let before = self.entries.len();
        let ttl_ms = self.policy.ttl_ms;
        self.entries
            .retain(|_, entry| !is_expired(entry, now_ms, ttl_ms));

        if self.entries.len() > self.policy.max_entries {
            let excess = self.entries.len() - self.policy.max_entries;
            let mut order: Vec<(bool, i64, String)> = self
                .entries
                .values()
                .map(|entry| {
                    let is_accepted = entry.receipt.status == ReceiptStatus::Accepted;
                    (
                        is_accepted,
                        entry.receipt.updated_at,
                        entry.receipt.request_id.clone(),
                    )
                })
                .collect();
            // Evict terminal entries (`false`) before uncertain `Accepted` ones (`true`).
            order.sort_unstable();
            for (_, _, key) in order.into_iter().take(excess) {
                self.entries.remove(&key);
            }
        }

        let mut rows: Vec<&ReceiptEntry> = self.entries.values().collect();
        rows.sort_unstable_by(|a, b| {
            a.created_at
                .cmp(&b.created_at)
                .then_with(|| a.receipt.request_id.cmp(&b.receipt.request_id))
        });

        let mut buf = Vec::new();
        for entry in rows {
            serde_json::to_writer(&mut buf, entry)?;
            buf.push(b'\n');
        }

        // Release the append handle before atomic rename so Windows allows replacing `self.path`.
        drop(self.file.take());
        let write_result = fsx::write_private(&self.path, &buf);
        let reopened = open_private_append(&self.path)?;
        self.wal_bytes = reopened.metadata()?.len();
        self.file = Some(reopened);
        write_result?;

        Ok(before.saturating_sub(self.entries.len()))
    }

    fn append_and_sync(&mut self, entry: &ReceiptEntry) -> Result<(), ReceiptError> {
        let mut line = serde_json::to_vec(entry)?;
        line.push(b'\n');
        let file = match self.file.as_mut() {
            Some(file) => file,
            None => {
                let reopened = open_private_append(&self.path)?;
                self.file.insert(reopened)
            }
        };
        file.write_all(&line)?;
        file.sync_data()?;
        self.wal_bytes = self.wal_bytes.saturating_add(line.len() as u64);
        Ok(())
    }

    fn maybe_compact(&mut self, now_ms: i64) -> Result<(), ReceiptError> {
        if self.wal_bytes > self.policy.max_wal_bytes
            || self.entries.len() > self.policy.max_entries
        {
            let _ = self.compact(now_ms)?;
        }
        Ok(())
    }
}

impl ReceiptEntry {
    fn session_id(&self) -> Option<SessionId> {
        self.receipt.session_id
    }
}

/// Computes a lowercase hex SHA-256 fingerprint for a mutation payload so a
/// reused `request_id` carrying different content is surfaced as a conflict.
pub fn hash_payload(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// Validates a client-supplied `request_id`.
pub fn validate_request_id(request_id: &str) -> Result<(), ReceiptError> {
    if request_id.trim().is_empty() {
        return Err(ReceiptError::InvalidRequestId("must not be empty"));
    }
    if request_id.len() > MAX_REQUEST_ID_LEN {
        return Err(ReceiptError::InvalidRequestId("exceeds 128 bytes"));
    }
    if request_id.chars().any(|ch| ch.is_control()) {
        return Err(ReceiptError::InvalidRequestId(
            "must not contain control characters",
        ));
    }
    Ok(())
}

fn is_expired(entry: &ReceiptEntry, now_ms: i64, ttl_ms: i64) -> bool {
    if ttl_ms <= 0 {
        return false;
    }
    now_ms.saturating_sub(entry.receipt.updated_at) > ttl_ms
}

pub(crate) fn open_private_append(path: &Path) -> std::io::Result<File> {
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(path)?;
    fsx::restrict(path)?;
    Ok(file)
}

fn read_bounded_line(
    reader: &mut impl BufRead,
    out: &mut Vec<u8>,
    max_bytes: usize,
) -> std::io::Result<usize> {
    let mut total = 0usize;
    let mut discarding = false;
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            return Ok(total);
        }
        let (take, done) = match available.iter().position(|&b| b == b'\n') {
            Some(idx) => (idx + 1, true),
            None => (available.len(), false),
        };
        if !discarding && out.len().saturating_add(take) <= max_bytes {
            out.extend_from_slice(&available[..take]);
        } else {
            discarding = true;
            // Force JSON decode failure for oversized lines while still counting bytes.
            out.clear();
            out.push(b'!');
        }
        reader.consume(take);
        total = total.saturating_add(take);
        if done {
            return Ok(total);
        }
    }
}

fn trim_ascii_whitespace(bytes: &[u8]) -> &[u8] {
    let start = bytes
        .iter()
        .position(|b| !b.is_ascii_whitespace())
        .unwrap_or(bytes.len());
    let end = bytes
        .iter()
        .rposition(|b| !b.is_ascii_whitespace())
        .map(|idx| idx + 1)
        .unwrap_or(start);
    &bytes[start..end]
}

/// Removes an existing receipt file if present (utility for tests or reset paths).
pub fn remove_wal(path: &Path) -> std::io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tempfile::tempdir;

    #[test]
    fn begin_deduplicates_retries_and_flags_conflicts() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("receipts.jsonl");
        let mut store = ReceiptStore::open(&path, ReceiptPolicy::default()).unwrap();
        let session = SessionId::new();
        let hash_a = hash_payload(b"hello");
        let hash_b = hash_payload(b"different");

        let first = store
            .begin(
                "req-1",
                MutationKind::Prompt,
                Some(session),
                Some(hash_a.clone()),
                1_000,
            )
            .unwrap();
        assert!(
            matches!(first, ReceiptOutcome::Recorded(e) if e.receipt.status == ReceiptStatus::Accepted)
        );

        store
            .complete("req-1", Some(json!({"turn": 1})), 1_200)
            .unwrap();

        let retry = store
            .begin(
                "req-1",
                MutationKind::Prompt,
                Some(session),
                Some(hash_a),
                1_500,
            )
            .unwrap();
        match retry {
            ReceiptOutcome::Duplicate(entry) => {
                assert_eq!(entry.receipt.status, ReceiptStatus::Completed);
                assert_eq!(entry.receipt.result, Some(json!({"turn": 1})));
            }
            other => panic!("expected duplicate, got {other:?}"),
        }

        let payload_conflict = store
            .begin(
                "req-1",
                MutationKind::Prompt,
                Some(session),
                Some(hash_b),
                1_600,
            )
            .unwrap();
        assert!(matches!(payload_conflict, ReceiptOutcome::Conflict { .. }));

        let kind_conflict = store
            .begin("req-1", MutationKind::Stop, Some(session), None, 1_600)
            .unwrap();
        assert!(matches!(kind_conflict, ReceiptOutcome::Conflict { .. }));

        let session_conflict = store
            .begin(
                "req-1",
                MutationKind::Prompt,
                Some(SessionId::new()),
                None,
                1_600,
            )
            .unwrap();
        assert!(matches!(session_conflict, ReceiptOutcome::Conflict { .. }));
    }

    #[test]
    fn reopen_ignores_truncated_tail_and_preserves_uncertain_entries() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("receipts.jsonl");
        let s1 = SessionId::new();
        {
            let mut store = ReceiptStore::open(&path, ReceiptPolicy::default()).unwrap();
            store
                .begin("req-done", MutationKind::Prompt, Some(s1), None, 100)
                .unwrap();
            store.fail("req-done", "harness exited", 150).unwrap();
            store
                .begin("req-inflight", MutationKind::Stop, Some(s1), None, 200)
                .unwrap();
        }

        // Simulate power loss halfway through appending a third line.
        let mut raw = OpenOptions::new().append(true).open(&path).unwrap();
        raw.write_all(b"{\"request_id\":\"req-cut\",\"status\":\"accep")
            .unwrap();
        raw.sync_data().unwrap();
        drop(raw);

        let mut reopened = ReceiptStore::open(&path, ReceiptPolicy::default()).unwrap();
        assert!(reopened.recovery().ignored_truncated_tail);
        assert_eq!(reopened.recovery().skipped_corrupt_lines, 0);
        assert_eq!(reopened.len(), 2);
        assert_eq!(
            reopened.get("req-done").unwrap().receipt.status,
            ReceiptStatus::Failed
        );
        let uncertain = reopened.uncertain_entries();
        assert_eq!(uncertain.len(), 1);
        assert_eq!(uncertain[0].receipt.request_id, "req-inflight");

        // Subsequent append after tail trim reloads cleanly without warnings.
        reopened
            .begin("req-after", MutationKind::Close, Some(s1), None, 300)
            .unwrap();
        drop(reopened);

        let clean = ReceiptStore::open(&path, ReceiptPolicy::default()).unwrap();
        assert!(!clean.recovery().ignored_truncated_tail);
        assert_eq!(clean.len(), 3);
    }

    #[test]
    fn compact_drops_expired_and_trims_terminal_before_accepted() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("receipts.jsonl");
        let policy = ReceiptPolicy {
            ttl_ms: 1_000,
            max_entries: 2,
            max_wal_bytes: 10 * 1024 * 1024,
        };
        let mut store = ReceiptStore::open(&path, policy).unwrap();
        store
            .begin("old-done", MutationKind::Prompt, None, None, 100)
            .unwrap();
        store.complete("old-done", None, 150).unwrap();
        store
            .begin("inflight", MutationKind::Prompt, None, None, 900)
            .unwrap();

        // Force a 3rd entry at t=950; auto-compact keeps `inflight` + `newest` over `old-done`.
        store
            .begin("newest", MutationKind::Prompt, None, None, 950)
            .unwrap();
        assert_eq!(store.len(), 2);
        assert!(store.get("inflight").is_some());
        assert!(store.get("newest").is_some());
        assert!(store.get("old-done").is_none());

        // Advance past TTL and verify explicit compaction clears both.
        let dropped = store.compact(5_000).unwrap();
        assert_eq!(dropped, 2);
        assert!(store.is_empty());

        remove_wal(&path).unwrap();
        assert!(!path.exists());
    }

    #[test]
    fn rejects_invalid_request_ids() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("receipts.jsonl");
        let mut store = ReceiptStore::open(&path, ReceiptPolicy::default()).unwrap();
        assert!(matches!(
            store.begin("   ", MutationKind::Prompt, None, None, 1),
            Err(ReceiptError::InvalidRequestId(_))
        ));
        assert!(matches!(
            store.begin("bad\nid", MutationKind::Prompt, None, None, 1),
            Err(ReceiptError::InvalidRequestId(_))
        ));
        let long = "a".repeat(MAX_REQUEST_ID_LEN + 1);
        assert!(matches!(
            store.begin(&long, MutationKind::Prompt, None, None, 1),
            Err(ReceiptError::InvalidRequestId(_))
        ));
    }

    #[test]
    fn automatic_size_compaction_shrinks_rewritten_wal() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("receipts.jsonl");
        let policy = ReceiptPolicy {
            ttl_ms: 60_000,
            max_entries: 64,
            max_wal_bytes: 512,
        };
        let mut store = ReceiptStore::open(&path, policy).unwrap();
        store
            .begin("same", MutationKind::Prompt, None, None, 10)
            .unwrap();
        for step in 0..12 {
            store
                .complete("same", Some(json!({"step": step})), 20 + step)
                .unwrap();
        }
        assert!(store.wal_bytes() <= 512);
        assert_eq!(store.len(), 1);
        assert_eq!(
            store.get("same").unwrap().receipt.result,
            Some(json!({"step": 11}))
        );
    }

    #[test]
    fn reopen_terminates_valid_final_record_missing_newline() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("receipts.jsonl");
        let entry = ReceiptEntry {
            receipt: Receipt {
                request_id: "no-nl".into(),
                session_id: None,
                status: ReceiptStatus::Completed,
                result: None,
                error: None,
                updated_at: 10,
            },
            kind: MutationKind::Stop,
            created_at: 10,
            payload_hash: None,
        };
        let raw = serde_json::to_vec(&entry).unwrap();
        fs::write(&path, raw).unwrap();

        let mut store = ReceiptStore::open(&path, ReceiptPolicy::default()).unwrap();
        assert!(!store.recovery().ignored_truncated_tail);
        store
            .begin("second", MutationKind::Close, None, None, 20)
            .unwrap();
        drop(store);

        let reloaded = ReceiptStore::open(&path, ReceiptPolicy::default()).unwrap();
        assert_eq!(reloaded.len(), 2);
        assert!(reloaded.get("no-nl").is_some());
        assert!(reloaded.get("second").is_some());
    }

    #[test]
    fn upsert_receipt_progresses_accepted_and_locks_terminal_and_respects_ttl() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("receipts.wal");
        let policy = ReceiptPolicy {
            ttl_ms: 100,
            max_entries: 64,
            max_wal_bytes: 1024 * 1024,
        };
        let mut store = ReceiptStore::open(&path, policy).unwrap();
        let accepted = Receipt {
            request_id: "req-1".into(),
            session_id: None,
            status: ReceiptStatus::Accepted,
            result: None,
            error: None,
            updated_at: 10,
        };
        assert!(
            store
                .upsert_receipt(accepted.clone(), MutationKind::Prompt, 10)
                .unwrap()
        );
        assert!(
            !store
                .upsert_receipt(accepted, MutationKind::Prompt, 12)
                .unwrap(),
            "duplicate Accepted must not overwrite"
        );
        let completed = Receipt {
            request_id: "req-1".into(),
            session_id: None,
            status: ReceiptStatus::Completed,
            result: Some(json!({"ok": true})),
            error: None,
            updated_at: 20,
        };
        assert!(
            store
                .upsert_receipt(completed.clone(), MutationKind::Other, 20)
                .unwrap()
        );
        assert!(
            !store
                .upsert_receipt(completed, MutationKind::Other, 25)
                .unwrap(),
            "terminal Completed receipt must be immutable"
        );
        assert!(store.get_active("req-1", 100).is_some());
        assert!(store.get_active("req-1", 121).is_none());
    }
}

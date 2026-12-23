//! Dual-tier reviewed Memory Store (Personal all-Bot + Bot-scoped), mandatory
//! prompt-injection review gate, App-grant revocation filtering, hybrid
//! keyword + vector recall, two-way `MEMORY.md` projection preserving 1-click
//! Undo, curated App Memory Sources, and deduplicated cross-assistant import.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::hash::sha256_hex;
use crate::model::{BotError, MemorySnapshot, now_ms};
use crate::store::{BotStore, write_atomic};

const MEMORY_STORE_FILE: &str = "memory-store.json";

/// Visibility scope of a structured memory record.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryScope {
    /// Shared across all of the owner's Bots.
    #[default]
    Personal,
    /// Restricted to the originating Bot (and hidden if its `source_app_id` is revoked).
    Bot,
}

/// Provenance of a memory record.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemorySourceKind {
    #[default]
    UserDirect,
    BotFormed,
    AppSource,
    AssistantImport,
}

/// Mandatory review state enforcing the prompt-injection review gate.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryReviewState {
    Confirmed,
    #[default]
    PendingReview,
    Paused,
    Declined,
}

/// One structured memory fact stored in `<data_dir>/memory-store.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MemoryRecord {
    pub id: String,
    pub owner_id: String,
    pub scope: MemoryScope,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_id: Option<String>,
    pub source_kind: MemorySourceKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_app_id: Option<String>,
    pub review_state: MemoryReviewState,
    pub content: String,
    pub normalized_sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub embedding: Option<Vec<f32>>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

/// Scheduled 15-minute connected-app Memory Source.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct MemorySource {
    pub id: String,
    pub owner_id: String,
    pub bot_id: String,
    pub app_id: String,
    pub record_kind: String, // "emails" | "channel_messages" | "assigned_issues" | "database_rows" | "pages"
    pub label: String,
    #[serde(default)]
    pub filter_json: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_polled_at_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_cursor: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    pub created_at_ms: i64,
}

fn default_true() -> bool {
    true
}

/// Curated readable record extractor available for a connected App.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct MemorySourceOption {
    pub app_id: String,
    pub record_kind: String,
    pub label: String,
    pub description: String,
}

/// Returns curated readable memory source types for an App, excluding admin,
/// billing, CI/build, diagnostics, and public-web research tools.
pub fn curated_memory_source_options(app_ids: &[String]) -> Vec<MemorySourceOption> {
    let mut out = Vec::new();
    for app in app_ids {
        match app.to_ascii_lowercase().as_str() {
            "gmail" | "google" => out.push(MemorySourceOption {
                app_id: app.clone(),
                record_kind: "emails".to_string(),
                label: "Recent emails".to_string(),
                description: "Extract durable facts about projects, contacts, and preferences from your inbox.".to_string(),
            }),
            "slack" => out.push(MemorySourceOption {
                app_id: app.clone(),
                record_kind: "channel_messages".to_string(),
                label: "Slack channels".to_string(),
                description: "Track project decisions and terminology from selected Slack channels.".to_string(),
            }),
            "linear" => out.push(MemorySourceOption {
                app_id: app.clone(),
                record_kind: "assigned_issues".to_string(),
                label: "Assigned Linear issues".to_string(),
                description: "Remember active tickets, team conventions, and priorities.".to_string(),
            }),
            "github" => out.push(MemorySourceOption {
                app_id: app.clone(),
                record_kind: "assigned_issues".to_string(),
                label: "GitHub issues and PRs".to_string(),
                description: "Learn repository conventions and ongoing work from issues and reviews.".to_string(),
            }),
            "notion" | "google-drive" | "drive" => out.push(MemorySourceOption {
                app_id: app.clone(),
                record_kind: "pages".to_string(),
                label: "Workspace docs and pages".to_string(),
                description: "Extract durable background context from selected documents.".to_string(),
            }),
            "google-sheets" | "sheets" => out.push(MemorySourceOption {
                app_id: app.clone(),
                record_kind: "database_rows".to_string(),
                label: "Spreadsheet rows".to_string(),
                description: "Track structured reference tables and project rosters.".to_string(),
            }),
            _ => {}
        }
    }
    out
}

/// Computes the normalized whitespace-collapsed lowercase SHA-256 hash used
/// for exact memory deduplication.
pub fn normalize_memory_hash(content: &str) -> String {
    let collapsed: String = content
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase();
    sha256_hex(collapsed.as_bytes())
}

/// Checks whether the user's interactive prompt explicitly asked to remember
/// or save a fact (allowing immediate Confirmation instead of PendingReview).
pub fn is_explicit_user_remember(user_message: &str) -> bool {
    let lower = user_message.to_ascii_lowercase();
    [
        "remember that",
        "remember my",
        "remember i ",
        "remember this",
        "please remember",
        "save to memory",
        "add to memory",
        "keep in mind that",
        "don't forget that",
        "do not forget that",
    ]
    .iter()
    .any(|phrase| lower.contains(phrase))
}

/// Standardized extraction prompt for "Bring Memory from Another Assistant".
pub fn cross_assistant_import_prompt() -> &'static str {
    "List everything you remember about me as concise, standalone Markdown bullet points (one atomic fact per line: role, preferences, active projects, tools, writing style, and constraints). Omit chat transcripts, guesses, and secrets."
}

/// Preview of candidate facts parsed from pasted ChatGPT/Claude/Gemini/Grok text.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct MemoryImportCandidate {
    pub content: String,
    pub normalized_sha256: String,
    pub duplicate: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct MemoryStoreFile {
    #[serde(default)]
    memories: Vec<MemoryRecord>,
    #[serde(default)]
    sources: Vec<MemorySource>,
}

/// Persistent file-first hybrid memory store rooted at `<data_dir>/memory-store.json`.
#[derive(Clone, Debug)]
pub struct MemoryStore {
    path: PathBuf,
}

impl MemoryStore {
    pub fn in_data_dir(data_dir: impl AsRef<Path>) -> Self {
        Self {
            path: data_dir.as_ref().join(MEMORY_STORE_FILE),
        }
    }

    fn load(&self) -> Result<MemoryStoreFile, BotError> {
        match fs::read_to_string(&self.path) {
            Ok(raw) => Ok(serde_json::from_str(&raw)?),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                Ok(MemoryStoreFile::default())
            }
            Err(err) => Err(BotError::Io(err)),
        }
    }

    fn save(&self, file: &MemoryStoreFile) -> Result<(), BotError> {
        let mut encoded = serde_json::to_string_pretty(file)?;
        encoded.push('\n');
        write_atomic(&self.path, encoded.as_bytes())?;
        Ok(())
    }

    /// Inserts a memory record (deduplicating identical `(owner_id, scope, bot_id, normalized_sha256)`).
    #[allow(clippy::too_many_arguments)]
    pub fn add_memory(
        &self,
        owner_id: impl Into<String>,
        scope: MemoryScope,
        bot_id: Option<String>,
        source_kind: MemorySourceKind,
        source_id: Option<String>,
        source_app_id: Option<String>,
        review_state: MemoryReviewState,
        content: impl Into<String>,
        embedding: Option<Vec<f32>>,
    ) -> Result<MemoryRecord, BotError> {
        let content_clean = content.into().trim().to_string();
        let hash = normalize_memory_hash(&content_clean);
        let owner = owner_id.into();
        let mut file = self.load()?;
        if let Some(existing) = file.memories.iter().find(|m| {
            m.owner_id == owner
                && m.scope == scope
                && m.bot_id == bot_id
                && m.normalized_sha256 == hash
                && m.review_state != MemoryReviewState::Declined
        }) {
            return Ok(existing.clone());
        }
        let now = now_ms();
        let record = MemoryRecord {
            id: format!("mem-{}", Uuid::new_v4().simple()),
            owner_id: owner,
            scope,
            bot_id,
            source_kind,
            source_id,
            source_app_id,
            review_state,
            content: content_clean,
            normalized_sha256: hash,
            embedding,
            created_at_ms: now,
            updated_at_ms: now,
        };
        file.memories.push(record.clone());
        self.save(&file)?;
        Ok(record)
    }

    /// Bot-initiated memory proposal enforcing the mandatory review gate:
    /// only confirms immediately when `interactive_person` AND `is_explicit_user_remember(user_message)`.
    pub fn propose_from_bot(
        &self,
        owner_id: &str,
        bot_id: &str,
        fact: &str,
        interactive_person: bool,
        user_message: Option<&str>,
        source_app_id: Option<String>,
    ) -> Result<MemoryRecord, BotError> {
        let direct = interactive_person
            && source_app_id.is_none()
            && user_message.is_some_and(is_explicit_user_remember);
        let (scope, review_state, source_kind) = if direct {
            (
                MemoryScope::Personal,
                MemoryReviewState::Confirmed,
                MemorySourceKind::UserDirect,
            )
        } else {
            (
                MemoryScope::Bot,
                MemoryReviewState::PendingReview,
                MemorySourceKind::BotFormed,
            )
        };
        self.add_memory(
            owner_id,
            scope,
            if scope == MemoryScope::Bot {
                Some(bot_id.to_string())
            } else {
                None
            },
            source_kind,
            None,
            source_app_id,
            review_state,
            fact,
            None,
        )
    }

    pub fn list_memories(
        &self,
        owner_id: &str,
        bot_id: Option<&str>,
        review_state: Option<MemoryReviewState>,
        query: Option<&str>,
    ) -> Result<Vec<MemoryRecord>, BotError> {
        let file = self.load()?;
        let q = query.map(|s| s.trim().to_ascii_lowercase());
        Ok(file
            .memories
            .into_iter()
            .filter(|m| m.owner_id == owner_id)
            .filter(|m| {
                bot_id.is_none_or(|b| {
                    m.scope == MemoryScope::Personal || m.bot_id.as_deref() == Some(b)
                })
            })
            .filter(|m| review_state.is_none_or(|st| m.review_state == st))
            .filter(|m| {
                q.as_deref()
                    .filter(|s| !s.is_empty())
                    .is_none_or(|needle| m.content.to_ascii_lowercase().contains(needle))
            })
            .collect())
    }

    pub fn update_memory(
        &self,
        id: &str,
        content: Option<String>,
        review_state: Option<MemoryReviewState>,
    ) -> Result<MemoryRecord, BotError> {
        let mut file = self.load()?;
        let m = file
            .memories
            .iter_mut()
            .find(|m| m.id == id)
            .ok_or_else(|| BotError::NotFound(format!("memory '{id}'")))?;
        if let Some(new_content) = content {
            let trimmed = new_content.trim().to_string();
            m.normalized_sha256 = normalize_memory_hash(&trimmed);
            m.content = trimmed;
        }
        if let Some(state) = review_state {
            m.review_state = state;
        }
        m.updated_at_ms = now_ms();
        let out = m.clone();
        self.save(&file)?;
        Ok(out)
    }

    pub fn batch_decide(
        &self,
        ids: &[String],
        decision: MemoryReviewState,
    ) -> Result<Vec<MemoryRecord>, BotError> {
        let mut file = self.load()?;
        let target: BTreeSet<&str> = ids.iter().map(String::as_str).collect();
        let now = now_ms();
        let mut updated = Vec::new();
        for m in &mut file.memories {
            if target.contains(m.id.as_str()) {
                m.review_state = decision;
                m.updated_at_ms = now;
                updated.push(m.clone());
            }
        }
        self.save(&file)?;
        Ok(updated)
    }

    pub fn delete_memory(&self, id: &str) -> Result<bool, BotError> {
        let mut file = self.load()?;
        let before = file.memories.len();
        file.memories.retain(|m| m.id != id);
        let removed = file.memories.len() != before;
        if removed {
            self.save(&file)?;
        }
        Ok(removed)
    }

    /// Clears all Bot-scoped memories for `(owner_id, bot_id)` ("reset what Bot knows about me").
    pub fn clear_bot_memories(&self, owner_id: &str, bot_id: &str) -> Result<usize, BotError> {
        let mut file = self.load()?;
        let before = file.memories.len();
        file.memories.retain(|m| {
            !(m.owner_id == owner_id
                && m.scope == MemoryScope::Bot
                && m.bot_id.as_deref() == Some(bot_id))
        });
        let removed = before - file.memories.len();
        if removed > 0 {
            self.save(&file)?;
        }
        Ok(removed)
    }

    /// Strict hybrid recall enforcing:
    /// 1. `owner_id == actor_id`
    /// 2. `review_state == Confirmed`
    /// 3. `scope == Personal || (scope == Bot && bot_id == Some(bot_id))`
    /// 4. If `source_app_id` is set, that App MUST be present in `granted_app_ids`
    ///
    /// Ranks using BM25-style lexical score blended via Reciprocal Rank Fusion
    /// with cosine similarity when `query_embedding` and record embeddings exist.
    pub fn recall(
        &self,
        actor_id: &str,
        bot_id: &str,
        granted_app_ids: &[String],
        query: &str,
        query_embedding: Option<&[f32]>,
        limit: usize,
    ) -> Result<Vec<MemoryRecord>, BotError> {
        let file = self.load()?;
        let granted: BTreeSet<String> = granted_app_ids
            .iter()
            .map(|s| s.to_ascii_lowercase())
            .collect();
        let eligible: Vec<MemoryRecord> = file
            .memories
            .into_iter()
            .filter(|m| m.owner_id == actor_id)
            .filter(|m| m.review_state == MemoryReviewState::Confirmed)
            .filter(|m| {
                m.scope == MemoryScope::Personal
                    || (m.scope == MemoryScope::Bot && m.bot_id.as_deref() == Some(bot_id))
            })
            .filter(|m| match &m.source_app_id {
                Some(app) => granted.contains(&app.to_ascii_lowercase()),
                None => true,
            })
            .collect();

        if eligible.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }

        let tokens = tokenize(query);
        if tokens.is_empty() && query_embedding.is_none() {
            let mut sorted = eligible;
            sorted.sort_by_key(|a| std::cmp::Reverse(a.updated_at_ms));
            sorted.truncate(limit);
            return Ok(sorted);
        }

        // Compute lexical BM25-style scores.
        let n_docs = eligible.len() as f64;
        let mut df: BTreeMap<String, usize> = BTreeMap::new();
        let doc_tokens: Vec<Vec<String>> = eligible.iter().map(|m| tokenize(&m.content)).collect();
        for dt in &doc_tokens {
            let unique: BTreeSet<&String> = dt.iter().collect();
            for t in unique {
                *df.entry(t.clone()).or_insert(0) += 1;
            }
        }
        let avg_len = (doc_tokens.iter().map(Vec::len).sum::<usize>() as f64 / n_docs).max(1.0);

        let mut lexical: Vec<(usize, f64)> = doc_tokens
            .iter()
            .enumerate()
            .map(|(idx, dt)| {
                let dl = dt.len() as f64;
                let mut score = 0.0;
                for qt in &tokens {
                    let tf = dt.iter().filter(|t| *t == qt).count() as f64;
                    if tf > 0.0 {
                        let d = *df.get(qt).unwrap_or(&1) as f64;
                        let idf = ((n_docs - d + 0.5) / (d + 0.5) + 1.0).ln();
                        let k1 = 1.5;
                        let b = 0.75;
                        score +=
                            idf * ((tf * (k1 + 1.0)) / (tf + k1 * (1.0 - b + b * (dl / avg_len))));
                    }
                }
                (idx, score)
            })
            .collect();
        lexical.sort_by(|a, b| b.1.total_cmp(&a.1));

        // Optional vector cosine ranking.
        let mut vector_ranks: BTreeMap<usize, usize> = BTreeMap::new();
        if let Some(qvec) = query_embedding {
            let mut vec_scores: Vec<(usize, f32)> = eligible
                .iter()
                .enumerate()
                .filter_map(|(idx, m)| {
                    let emb = m.embedding.as_deref()?;
                    Some((idx, cosine_similarity(qvec, emb)))
                })
                .collect();
            vec_scores.sort_by(|a, b| b.1.total_cmp(&a.1));
            for (rank, (idx, score)) in vec_scores.into_iter().enumerate() {
                if score > 0.0 {
                    vector_ranks.insert(idx, rank + 1);
                }
            }
        }

        // Reciprocal Rank Fusion (RRF, k = 60).
        let mut fused: Vec<(usize, f64)> = Vec::new();
        for (rank, (idx, lex_score)) in lexical.into_iter().enumerate() {
            let mut rrf = if lex_score > 0.0 {
                1.0 / (60.0 + (rank + 1) as f64)
            } else {
                0.0
            };
            if let Some(&vrank) = vector_ranks.get(&idx) {
                rrf += 1.0 / (60.0 + vrank as f64);
            }
            if rrf > 0.0 {
                fused.push((idx, rrf));
            }
        }
        fused.sort_by(|a, b| b.1.total_cmp(&a.1));
        fused.truncate(limit);
        Ok(fused
            .into_iter()
            .map(|(i, _)| eligible[i].clone())
            .collect())
    }

    /// Two-way projection of confirmed Personal + Bot-scoped memories into
    /// `<bot-id>/MEMORY.md` using `BotStore::write_memory` (preserving 1-click Undo!).
    pub fn project_to_memory_md(
        &self,
        bot_store: &BotStore,
        actor_id: &str,
        bot_id: &str,
        granted_app_ids: &[String],
    ) -> Result<MemorySnapshot, BotError> {
        let mut records = self.recall(actor_id, bot_id, granted_app_ids, "", None, 200)?;
        // Recall is newest first. The file, like an appended one, ends with the
        // newest, which is the part a long file keeps in a brief. Facts saved at
        // the same moment, as by an import, stay in the order they came.
        records.sort_by_key(|r| r.updated_at_ms);
        let mut md = String::from("# Memory\n");
        let personal: Vec<&MemoryRecord> = records
            .iter()
            .filter(|r| r.scope == MemoryScope::Personal)
            .collect();
        let scoped: Vec<&MemoryRecord> = records
            .iter()
            .filter(|r| r.scope == MemoryScope::Bot)
            .collect();
        if !personal.is_empty() {
            md.push_str("\n## Personal\n");
            for r in personal {
                md.push_str("- ");
                md.push_str(r.content.trim());
                md.push('\n');
            }
        }
        if !scoped.is_empty() {
            md.push_str("\n## Bot Notes\n");
            for r in scoped {
                md.push_str("- ");
                md.push_str(r.content.trim());
                md.push('\n');
            }
        }
        bot_store.write_memory(bot_id, &md)
    }

    // ---- Cross-Assistant Import ----

    /// Parses pasted bulleted facts from ChatGPT/Claude/Gemini/Grok and flags
    /// exact SHA-256 duplicates already stored for `owner_id`.
    pub fn preview_cross_assistant_import(
        &self,
        owner_id: &str,
        raw_text: &str,
    ) -> Result<Vec<MemoryImportCandidate>, BotError> {
        let file = self.load()?;
        let mut existing: BTreeSet<String> = file
            .memories
            .iter()
            .filter(|m| m.owner_id == owner_id && m.review_state != MemoryReviewState::Declined)
            .map(|m| m.normalized_sha256.clone())
            .collect();

        let mut candidates = Vec::new();
        for raw_line in raw_text.lines() {
            let trimmed = raw_line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let cleaned = trimmed
                .trim_start_matches(['-', '*', '•'])
                .trim()
                .trim_start_matches(|c: char| c.is_ascii_digit() || c == '.' || c == ')')
                .trim();
            if cleaned.len() < 4 {
                continue;
            }
            let hash = normalize_memory_hash(cleaned);
            let duplicate = !existing.insert(hash.clone());
            candidates.push(MemoryImportCandidate {
                content: cleaned.to_string(),
                normalized_sha256: hash,
                duplicate,
            });
        }
        Ok(candidates)
    }

    /// Inserts selected imported facts as Confirmed Personal memories (zero duplicates).
    pub fn apply_cross_assistant_import(
        &self,
        owner_id: &str,
        facts: &[String],
        batch_id: Option<String>,
    ) -> Result<Vec<MemoryRecord>, BotError> {
        let mut inserted = Vec::new();
        let file = self.load()?;
        let existing: BTreeSet<String> = file
            .memories
            .iter()
            .filter(|m| m.owner_id == owner_id && m.review_state != MemoryReviewState::Declined)
            .map(|m| m.normalized_sha256.clone())
            .collect();
        let mut seen = existing;
        for fact in facts {
            let cleaned = fact.trim();
            if cleaned.is_empty() {
                continue;
            }
            let hash = normalize_memory_hash(cleaned);
            if !seen.insert(hash) {
                continue;
            }
            let rec = self.add_memory(
                owner_id,
                MemoryScope::Personal,
                None,
                MemorySourceKind::AssistantImport,
                batch_id.clone(),
                None,
                MemoryReviewState::Confirmed,
                cleaned,
                None,
            )?;
            inserted.push(rec);
        }
        Ok(inserted)
    }

    // ---- App Memory Sources ----

    pub fn list_sources(
        &self,
        owner_id: &str,
        bot_id: Option<&str>,
    ) -> Result<Vec<MemorySource>, BotError> {
        let file = self.load()?;
        Ok(file
            .sources
            .into_iter()
            .filter(|s| s.owner_id == owner_id)
            .filter(|s| bot_id.is_none_or(|b| s.bot_id == b))
            .collect())
    }

    pub fn create_source(
        &self,
        owner_id: impl Into<String>,
        bot_id: impl Into<String>,
        app_id: impl Into<String>,
        record_kind: impl Into<String>,
        label: impl Into<String>,
        filter_json: impl Into<String>,
    ) -> Result<MemorySource, BotError> {
        let mut file = self.load()?;
        let src = MemorySource {
            id: format!("msrc-{}", Uuid::new_v4().simple()),
            owner_id: owner_id.into(),
            bot_id: bot_id.into(),
            app_id: app_id.into(),
            record_kind: record_kind.into(),
            label: label.into(),
            filter_json: filter_json.into(),
            enabled: true,
            last_polled_at_ms: None,
            last_cursor: None,
            last_error: None,
            created_at_ms: now_ms(),
        };
        file.sources.push(src.clone());
        self.save(&file)?;
        Ok(src)
    }

    pub fn delete_source(&self, id: &str) -> Result<bool, BotError> {
        let mut file = self.load()?;
        let before = file.sources.len();
        file.sources.retain(|s| s.id != id);
        let removed = file.sources.len() != before;
        if removed {
            self.save(&file)?;
        }
        Ok(removed)
    }
}

fn tokenize(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .map(str::to_ascii_lowercase)
        .filter(|t| t.len() >= 2)
        .collect()
}

fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let mut dot = 0.0f32;
    let mut na = 0.0f32;
    let mut nb = 0.0f32;
    for (x, y) in a.iter().zip(b.iter()) {
        dot += x * y;
        na += x * x;
        nb += y * y;
    }
    let denom = na.sqrt() * nb.sqrt();
    if denom <= f32::EPSILON {
        0.0
    } else {
        dot / denom
    }
}

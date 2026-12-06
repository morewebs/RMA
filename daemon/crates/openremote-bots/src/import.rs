//! Secret-stripping bot folder importer supporting Orca, PandaCode, OpenClaw,
//! and plain Markdown folder layouts.
//!
//! Safety guarantees enforced on every import:
//! - Refuses symlinks so exported folders cannot read files outside themselves.
//! - Skips `.env*`, `*.key`, `*.pem`, `*secret*`, `*token*`, `*credential*`,
//!   `*.session*`, private key files, and secret directories, reporting every
//!   skipped path.
//! - Strips secret-looking JSON fields from source manifests and never copies
//!   raw connector credentials into `connectors.json`.
//! - Forces `permission_mode` to [`PermissionMode::AskForApproval`].
//! - Forces every imported automation to `paused = true`.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::model::{
    BotAutomationSpec, BotConfig, BotError, MemoryMode, PermissionMode, looks_like_raw_secret,
    normalize_handle, now_ms, slugify_bot_id, validate_bot_id,
};
use crate::store::BotStore;

const MAX_SCAN_DEPTH: usize = 8;
const MAX_IMPORT_FILE_BYTES: u64 = 2 * 1024 * 1024;

/// Detected source folder convention.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportLayout {
    Orca,
    PandaCode,
    OpenClaw,
    PlainMarkdown,
}

/// Reason an entry in the source folder was skipped during import.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkipReason {
    SecretFile,
    SecretDirectory,
    SecretMetadataField,
    SymlinkRefused,
    FileTooLarge,
    UnsupportedFile,
    MaxDepthExceeded,
}

/// One file, directory, or JSON field refused during import.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SkippedItem {
    pub relative_path: String,
    pub reason: SkipReason,
    pub detail: String,
}

/// Caller-supplied overrides for importing a bot folder into a [`BotStore`].
#[derive(Clone, Debug)]
pub struct ImportOptions {
    pub bot_id: Option<String>,
    pub name: Option<String>,
    pub handle: Option<String>,
    pub harness_id: String,
    pub machine_id: Option<String>,
    pub owner_name: Option<String>,
}

impl ImportOptions {
    /// Creates default import options bound to `harness_id`.
    pub fn new(harness_id: impl Into<String>) -> Self {
        Self {
            bot_id: None,
            name: None,
            handle: None,
            harness_id: harness_id.into(),
            machine_id: None,
            owner_name: None,
        }
    }
}

/// Preview produced by scanning a folder without modifying any store state.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ImportScan {
    pub detected_layout: ImportLayout,
    pub soul_path: Option<String>,
    pub soul_md: String,
    pub memory_path: Option<String>,
    pub memory_md: String,
    pub manifest_path: Option<String>,
    pub suggested_id: Option<String>,
    pub suggested_name: Option<String>,
    pub suggested_handle: Option<String>,
    pub avatar: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub memory_mode: MemoryMode,
    pub look_around_cron: Option<String>,
    pub memory_upkeep_cron: Option<String>,
    pub automations: Vec<BotAutomationSpec>,
    pub skipped: Vec<SkippedItem>,
    pub permission_downgraded: bool,
    pub warnings: Vec<String>,
}

/// Summary returned after committing an imported bot into a [`BotStore`].
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ImportReport {
    pub bot: BotConfig,
    pub detected_layout: ImportLayout,
    pub imported_soul_from: Option<String>,
    pub imported_memory_from: Option<String>,
    pub automations: Vec<BotAutomationSpec>,
    pub skipped: Vec<SkippedItem>,
    pub permission_downgraded: bool,
    pub warnings: Vec<String>,
}

/// Returns true when a filename matches a refused secret, key, token,
/// credential, environment, or session file pattern.
pub fn is_secret_filename(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return false;
    }
    if lower.starts_with(".env") {
        return true;
    }
    if lower.ends_with(".key")
        || lower.ends_with(".pem")
        || lower.ends_with(".p12")
        || lower.ends_with(".pfx")
        || lower.ends_with(".jks")
        || lower.ends_with(".keystore")
        || lower.ends_with(".kdbx")
        || lower.ends_with(".keychain")
        || lower.ends_with(".keychain-db")
    {
        return true;
    }
    if lower.contains("secret")
        || lower.contains("token")
        || lower.contains("credential")
        || lower.contains(".session")
        || lower == "session"
    {
        return true;
    }
    matches!(
        lower.as_str(),
        "id_rsa"
            | "id_ed25519"
            | "id_ecdsa"
            | "id_dsa"
            | ".netrc"
            | ".npmrc"
            | ".pypirc"
            | ".git-credentials"
    )
}

/// Returns true when a directory name indicates private keys or secret storage.
pub fn is_secret_dirname(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    lower.contains("secret")
        || lower.contains("token")
        || lower.contains("credential")
        || matches!(lower.as_str(), ".ssh" | ".aws" | ".gnupg" | ".git")
}

/// Scans `source_dir` safely without creating files in a store.
pub fn scan_import_folder(source_dir: &Path) -> Result<ImportScan, BotError> {
    let meta = fs::symlink_metadata(source_dir).map_err(|err| {
        BotError::ImportSource(format!("cannot inspect '{}': {err}", source_dir.display()))
    })?;
    if meta.file_type().is_symlink() {
        return Err(BotError::ImportSource(
            "import source root cannot be a symlink".to_string(),
        ));
    }
    if !meta.is_dir() {
        return Err(BotError::ImportSource(format!(
            "'{}' is not a directory",
            source_dir.display()
        )));
    }

    let mut skipped = Vec::new();
    let mut top_level_files: Vec<(String, PathBuf, u64)> = Vec::new();
    walk_source(
        source_dir,
        source_dir,
        0,
        &mut top_level_files,
        &mut skipped,
    )?;
    top_level_files.sort_by(|a, b| a.0.cmp(&b.0));

    let soul_choice = pick_ranked_file(
        &top_level_files,
        &[
            "SOUL.md",
            "soul.md",
            "IDENTITY.md",
            "identity.md",
            "PERSONA.md",
            "persona.md",
            "SYSTEM.md",
            "system.md",
            "prompt.md",
            "AGENTS.md",
        ],
    );
    let memory_choice = pick_ranked_file(
        &top_level_files,
        &["MEMORY.md", "memory.md", "NOTES.md", "notes.md"],
    );
    let manifest_choice = pick_ranked_file(
        &top_level_files,
        &[
            "pandacode-bot.json",
            "openclaw.json",
            "agent.json",
            "bot.json",
            "config.json",
        ],
    );
    let automations_choice =
        pick_ranked_file(&top_level_files, &["automations.json", "schedules.json"]);

    let mut used_paths = Vec::new();
    let mut warnings = Vec::new();

    let (soul_path, soul_md) = match soul_choice {
        Some((rel, path)) => {
            used_paths.push(rel.clone());
            let content = read_utf8_file(&path, &rel)?;
            if markdown_contains_raw_secret(&content) {
                warnings.push(format!(
                    "'{rel}' contains text resembling a raw token or key; review and remove secrets before using this bot"
                ));
            }
            (Some(rel), content)
        }
        None => (None, String::new()),
    };

    let (memory_path, memory_md) = match memory_choice {
        Some((rel, path)) => {
            used_paths.push(rel.clone());
            let content = read_utf8_file(&path, &rel)?;
            if markdown_contains_raw_secret(&content) {
                warnings.push(format!(
                    "'{rel}' contains text resembling a raw token or key; review and remove secrets before using this bot"
                ));
            }
            (Some(rel), content)
        }
        None => (None, String::new()),
    };

    let mut manifest_json: Option<Value> = None;
    let manifest_path = match manifest_choice {
        Some((rel, path)) => {
            used_paths.push(rel.clone());
            let raw = read_utf8_file(&path, &rel)?;
            let parsed: Value = serde_json::from_str(&raw)
                .map_err(|err| BotError::ImportSource(format!("invalid JSON in '{rel}': {err}")))?;
            report_secret_json_fields(&rel, "", &parsed, &mut skipped);
            manifest_json = Some(parsed);
            Some(rel)
        }
        None => None,
    };

    let mut automations = Vec::new();
    if let Some((rel, path)) = automations_choice {
        used_paths.push(rel.clone());
        let raw = read_utf8_file(&path, &rel)?;
        let parsed: Value = serde_json::from_str(&raw)
            .map_err(|err| BotError::ImportSource(format!("invalid JSON in '{rel}': {err}")))?;
        report_secret_json_fields(&rel, "", &parsed, &mut skipped);
        extract_automations_from_value(&parsed, &mut automations);
    }

    // Check remaining top-level files: inspect source connectors.json only to
    // record stripped secret fields, never copying raw connector credentials.
    for (rel, path, _size) in &top_level_files {
        if used_paths.iter().any(|u| u == rel) {
            continue;
        }
        if rel.eq_ignore_ascii_case("connectors.json") {
            if let Ok(raw) = fs::read_to_string(path) {
                if let Ok(val) = serde_json::from_str::<Value>(&raw) {
                    report_secret_json_fields(rel, "", &val, &mut skipped);
                }
            }
            skipped.push(SkippedItem {
                relative_path: rel.clone(),
                reason: SkipReason::SecretFile,
                detail: "connector configs are not imported automatically; reconnect platforms using the OS keychain".to_string(),
            });
            continue;
        }
        skipped.push(SkippedItem {
            relative_path: rel.clone(),
            reason: SkipReason::UnsupportedFile,
            detail:
                "only SOUL.md, MEMORY.md, safe manifest fields, and paused automations are imported"
                    .to_string(),
        });
    }

    let detected_layout = detect_layout(
        manifest_path.as_deref(),
        manifest_json.as_ref(),
        soul_path.as_deref(),
    );

    let mut suggested_id = None;
    let mut suggested_name = None;
    let mut suggested_handle = None;
    let mut avatar = None;
    let mut model = None;
    let mut effort = None;
    let mut memory_mode = MemoryMode::Openremote;
    let mut look_around_cron = None;
    let mut memory_upkeep_cron = None;
    let mut permission_downgraded = false;

    if let Some(ref val) = manifest_json {
        if let Some(obj) = val.as_object() {
            suggested_id = json_str(obj, &["id", "bot_id", "botId", "slug"]);
            suggested_name = json_str(obj, &["name", "display_name", "displayName", "title"]);
            suggested_handle = json_str(obj, &["handle", "username", "mention"]);
            avatar = json_str(obj, &["avatar", "icon"]);
            model = json_str(obj, &["model", "default_model", "defaultModel"]);
            effort = json_str(obj, &["effort", "reasoning_effort", "reasoningEffort"]);
            look_around_cron = json_str(obj, &["look_around_cron", "lookAroundCron"]);
            memory_upkeep_cron = json_str(obj, &["memory_upkeep_cron", "memoryUpkeepCron"]);

            if let Some(mm) = json_str(obj, &["memory_mode", "memoryMode"]) {
                if mm.eq_ignore_ascii_case("harness_native") || mm.eq_ignore_ascii_case("native") {
                    memory_mode = MemoryMode::HarnessNative;
                }
            }

            if let Some(perm) = json_str(
                obj,
                &[
                    "permission_mode",
                    "permissionMode",
                    "approval_policy",
                    "approvalPolicy",
                ],
            ) {
                let norm = perm.trim().to_ascii_lowercase().replace('-', "_");
                if !matches!(
                    norm.as_str(),
                    "ask_for_approval" | "ask" | "default" | "on_request"
                ) {
                    permission_downgraded = true;
                    warnings.push(format!(
                        "source permission_mode '{perm}' was downgraded to 'ask_for_approval' on import"
                    ));
                }
            }

            if let Some(embedded) = obj.get("automations") {
                extract_automations_from_value(embedded, &mut automations);
            }
            if let Some(embedded) = obj.get("schedules") {
                extract_automations_from_value(embedded, &mut automations);
            }
        }
    }

    // Guarantee every single imported automation is paused regardless of input.
    for automation in &mut automations {
        automation.paused = true;
    }

    skipped.sort_by(|a, b| a.relative_path.cmp(&b.relative_path));

    Ok(ImportScan {
        detected_layout,
        soul_path,
        soul_md,
        memory_path,
        memory_md,
        manifest_path,
        suggested_id,
        suggested_name,
        suggested_handle,
        avatar,
        model,
        effort,
        memory_mode,
        look_around_cron,
        memory_upkeep_cron,
        automations,
        skipped,
        permission_downgraded,
        warnings,
    })
}

/// Imports a bot folder from `source_dir` into `store`, copying `SOUL.md` and
/// `MEMORY.md` while stripping secret files/fields, forcing `permission_mode`
/// to `AskForApproval`, and forcing all imported automations to `paused: true`.
pub fn import_bot_folder(
    store: &BotStore,
    source_dir: &Path,
    options: &ImportOptions,
) -> Result<ImportReport, BotError> {
    let mut scan = scan_import_folder(source_dir)?;
    if scan.soul_path.is_none()
        && scan.memory_path.is_none()
        && scan.manifest_path.is_none()
        && scan.automations.is_empty()
    {
        return Err(BotError::ImportSource(format!(
            "no recognizable bot files (SOUL.md, MEMORY.md, or manifest JSON) found in '{}'",
            source_dir.display()
        )));
    }

    let folder_name = source_dir
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("imported-bot");

    let bot_id = match &options.bot_id {
        Some(explicit) => {
            validate_bot_id(explicit)?;
            explicit.clone()
        }
        None => {
            let candidate = scan
                .suggested_id
                .as_deref()
                .or(scan.suggested_name.as_deref())
                .unwrap_or(folder_name);
            slugify_bot_id(candidate)
        }
    };

    let name = options
        .name
        .as_deref()
        .or(scan.suggested_name.as_deref())
        .unwrap_or(folder_name)
        .trim()
        .to_string();
    let name = if name.is_empty() {
        bot_id.clone()
    } else {
        name
    };

    let handle = match &options.handle {
        Some(explicit) => normalize_handle(explicit)?,
        None => match &scan.suggested_handle {
            Some(suggested) => normalize_handle(suggested).unwrap_or_else(|_| {
                let slug = slugify_bot_id(suggested);
                slug.chars().take(48).collect()
            }),
            None => bot_id.chars().take(48).collect(),
        },
    };

    // Pause scheduled bot execution on import whenever any cron or automation
    // came from outside OpenRemote so nothing fires before human review.
    let has_schedules = scan.look_around_cron.is_some()
        || scan.memory_upkeep_cron.is_some()
        || !scan.automations.is_empty();
    if has_schedules {
        scan.warnings.push(
            "imported automations and background schedules start paused until you resume them"
                .to_string(),
        );
    }

    let config = BotConfig {
        id: bot_id,
        name,
        handle,
        avatar: scan.avatar,
        machine_id: options.machine_id.clone(),
        harness_id: options.harness_id.trim().to_string(),
        model: scan.model,
        effort: scan.effort,
        // Always force ask-for-approval on import.
        permission_mode: PermissionMode::AskForApproval,
        memory_mode: scan.memory_mode,
        look_around_cron: scan.look_around_cron,
        memory_upkeep_cron: scan.memory_upkeep_cron,
        enabled: true,
        paused: has_schedules,
        owner_name: options.owner_name.clone(),
        created_at: now_ms(),
    };

    store.create_bot(&config, &scan.soul_md, &scan.memory_md)?;
    if !scan.automations.is_empty() {
        store.write_automations(&config.id, &scan.automations)?;
    }

    Ok(ImportReport {
        bot: config,
        detected_layout: scan.detected_layout,
        imported_soul_from: scan.soul_path,
        imported_memory_from: scan.memory_path,
        automations: scan.automations,
        skipped: scan.skipped,
        permission_downgraded: scan.permission_downgraded,
        warnings: scan.warnings,
    })
}

fn walk_source(
    root: &Path,
    current: &Path,
    depth: usize,
    top_level_files: &mut Vec<(String, PathBuf, u64)>,
    skipped: &mut Vec<SkippedItem>,
) -> Result<(), BotError> {
    if depth > MAX_SCAN_DEPTH {
        skipped.push(SkippedItem {
            relative_path: relative_posix(root, current),
            reason: SkipReason::MaxDepthExceeded,
            detail: format!("directory depth exceeded maximum of {MAX_SCAN_DEPTH}"),
        });
        return Ok(());
    }

    let mut entries = Vec::new();
    for entry in fs::read_dir(current)? {
        entries.push(entry?);
    }
    entries.sort_by_key(|e| e.file_name());

    for entry in entries {
        let path = entry.path();
        let rel = relative_posix(root, &path);
        let name = entry.file_name().to_string_lossy().to_string();
        let meta = fs::symlink_metadata(&path)?;
        let file_type = meta.file_type();

        if file_type.is_symlink() {
            skipped.push(SkippedItem {
                relative_path: rel,
                reason: SkipReason::SymlinkRefused,
                detail: "symlinks are refused during bot import".to_string(),
            });
            continue;
        }

        if file_type.is_dir() {
            if is_secret_dirname(&name) {
                skipped.push(SkippedItem {
                    relative_path: rel,
                    reason: SkipReason::SecretDirectory,
                    detail: "skipped private key or secret directory".to_string(),
                });
                continue;
            }
            walk_source(root, &path, depth + 1, top_level_files, skipped)?;
            continue;
        }

        if !file_type.is_file() {
            continue;
        }

        if is_secret_filename(&name) {
            skipped.push(SkippedItem {
                relative_path: rel,
                reason: SkipReason::SecretFile,
                detail: "refused sensitive secret, key, token, env, credential, or session file"
                    .to_string(),
            });
            continue;
        }

        let size = meta.len();
        if size > MAX_IMPORT_FILE_BYTES {
            skipped.push(SkippedItem {
                relative_path: rel,
                reason: SkipReason::FileTooLarge,
                detail: format!("file exceeds {MAX_IMPORT_FILE_BYTES} byte import limit"),
            });
            continue;
        }

        if depth == 0 {
            top_level_files.push((rel, path, size));
        } else {
            skipped.push(SkippedItem {
                relative_path: rel,
                reason: SkipReason::UnsupportedFile,
                detail: "nested file ignored (only top-level SOUL.md, MEMORY.md, manifest, and automations are imported)".to_string(),
            });
        }
    }
    Ok(())
}

fn pick_ranked_file(
    files: &[(String, PathBuf, u64)],
    candidates: &[&str],
) -> Option<(String, PathBuf)> {
    // Prefer exact case match first, then ASCII case-insensitive match.
    for candidate in candidates {
        if let Some((rel, path, _)) = files.iter().find(|(rel, _, _)| rel == candidate) {
            return Some((rel.clone(), path.clone()));
        }
    }
    for candidate in candidates {
        if let Some((rel, path, _)) = files
            .iter()
            .find(|(rel, _, _)| rel.eq_ignore_ascii_case(candidate))
        {
            return Some((rel.clone(), path.clone()));
        }
    }
    None
}

fn read_utf8_file(path: &Path, rel: &str) -> Result<String, BotError> {
    fs::read_to_string(path)
        .map_err(|err| BotError::ImportSource(format!("failed to read '{rel}' as UTF-8: {err}")))
}

fn detect_layout(
    manifest_path: Option<&str>,
    manifest_json: Option<&Value>,
    soul_path: Option<&str>,
) -> ImportLayout {
    if let Some(path) = manifest_path {
        let lower = path.to_ascii_lowercase();
        if lower == "pandacode-bot.json" {
            return ImportLayout::PandaCode;
        }
        if lower == "openclaw.json" || lower == "agent.json" {
            return ImportLayout::OpenClaw;
        }
        if let Some(obj) = manifest_json.and_then(Value::as_object) {
            if obj.contains_key("guard") || obj.contains_key("sharedChannels") {
                return ImportLayout::PandaCode;
            }
            if obj.contains_key("openclaw") || obj.contains_key("clawVersion") {
                return ImportLayout::OpenClaw;
            }
        }
        if lower == "bot.json" {
            return ImportLayout::Orca;
        }
        if lower == "config.json" {
            return ImportLayout::PandaCode;
        }
    }
    if let Some(soul) = soul_path {
        if soul.eq_ignore_ascii_case("IDENTITY.md") || soul.eq_ignore_ascii_case("AGENTS.md") {
            return ImportLayout::OpenClaw;
        }
    }
    ImportLayout::PlainMarkdown
}

fn is_secret_json_key(key: &str) -> bool {
    let lower = key.trim().to_ascii_lowercase();
    const MARKERS: &[&str] = &[
        "secret",
        "token",
        "password",
        "passwd",
        "api_key",
        "apikey",
        "private_key",
        "privatekey",
        "credential",
        "cookie",
        "session_key",
        "access_key",
        "oauth",
        "authorization",
        "signing_key",
    ];
    MARKERS.iter().any(|m| lower.contains(m))
}

fn report_secret_json_fields(
    file_rel: &str,
    prefix: &str,
    value: &Value,
    skipped: &mut Vec<SkippedItem>,
) {
    match value {
        Value::Object(map) => {
            for (key, child) in map {
                let pointer = if prefix.is_empty() {
                    key.clone()
                } else {
                    format!("{prefix}.{key}")
                };
                if is_secret_json_key(key) {
                    skipped.push(SkippedItem {
                        relative_path: format!("{file_rel}#{pointer}"),
                        reason: SkipReason::SecretMetadataField,
                        detail: "stripped secret-bearing field from imported JSON".to_string(),
                    });
                    continue;
                }
                if let Some(s) = child.as_str() {
                    if looks_like_raw_secret(s) {
                        skipped.push(SkippedItem {
                            relative_path: format!("{file_rel}#{pointer}"),
                            reason: SkipReason::SecretMetadataField,
                            detail: "stripped value resembling a raw secret from imported JSON"
                                .to_string(),
                        });
                        continue;
                    }
                }
                report_secret_json_fields(file_rel, &pointer, child, skipped);
            }
        }
        Value::Array(items) => {
            for (idx, item) in items.iter().enumerate() {
                let pointer = format!("{prefix}[{idx}]");
                report_secret_json_fields(file_rel, &pointer, item, skipped);
            }
        }
        _ => {}
    }
}

fn extract_automations_from_value(value: &Value, out: &mut Vec<BotAutomationSpec>) {
    let items = match value {
        Value::Array(arr) => arr.as_slice(),
        Value::Object(map) => match map.get("automations").or_else(|| map.get("schedules")) {
            Some(Value::Array(arr)) => arr.as_slice(),
            _ => return,
        },
        _ => return,
    };

    for (idx, item) in items.iter().enumerate() {
        let Some(obj) = item.as_object() else {
            continue;
        };
        let name = json_str(obj, &["name", "title", "id"])
            .unwrap_or_else(|| format!("Imported automation {}", idx + 1));
        let id = json_str(obj, &["id"]).unwrap_or_else(|| slugify_bot_id(&name));
        let trigger_type = json_str(obj, &["trigger_type", "triggerType", "type"])
            .unwrap_or_else(|| "cron".to_string());
        let schedule_or_event = json_str(
            obj,
            &["schedule_or_event", "schedule", "cron", "rrule", "event"],
        )
        .unwrap_or_default();
        let prompt = json_str(obj, &["prompt", "instruction", "message"]).unwrap_or_default();

        out.push(BotAutomationSpec {
            id,
            name,
            trigger_type,
            schedule_or_event,
            prompt,
            // Force paused on every imported automation.
            paused: true,
        });
    }
}

fn json_str(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<String> {
    for key in keys {
        if let Some(Value::String(s)) = obj.get(*key) {
            let trimmed = s.trim();
            if !trimmed.is_empty() && !looks_like_raw_secret(trimmed) {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

fn markdown_contains_raw_secret(content: &str) -> bool {
    if content.contains("-----BEGIN ") {
        return true;
    }
    content.split_whitespace().any(|tok| {
        let cleaned =
            tok.trim_matches(|c: char| matches!(c, '`' | '"' | '\'' | ',' | ';' | '(' | ')'));
        looks_like_raw_secret(cleaned)
    })
}

fn relative_posix(root: &Path, path: &Path) -> String {
    let rel = path.strip_prefix(root).unwrap_or(path);
    rel.to_string_lossy().replace('\\', "/")
}

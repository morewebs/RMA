//! Cross-App `SKILL.md` discovery, per-project enablement state, brief
//! injection formatting, and local-only `/skills` routes.
//!
//! Discovers `SKILL.md` folders across global and project roots (`.agents/skills`,
//! `.claude/skills`, `.codex/skills`, plus custom roots), parses YAML-style
//! frontmatter with strictly bounded file reads, persists enable/disable
//! toggles under `<data_dir>/skills-state.json`, and formats enabled skills
//! for Apps that do not read skill folders natively.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use axum::extract::{DefaultBodyLimit, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use openremote_core::fsx;
use serde::{Deserialize, Serialize};
use serde_json::json;

/// Maximum bytes read from a single `SKILL.md` file (256 KiB).
pub const MAX_SKILL_FILE_BYTES: u64 = 256 * 1024;

/// Maximum skills discovered in a single scan.
pub const MAX_DISCOVERED_SKILLS: usize = 512;

/// Maximum directory nesting depth scanned under any skill root.
pub const MAX_SCAN_DEPTH: usize = 4;

/// Maximum HTTP POST body size for `/skills/toggle` (128 KiB).
pub const MAX_SKILLS_HTTP_BODY_BYTES: usize = 128 * 1024;

/// Standard relative skill directories inspected under a home or project folder.
pub const STANDARD_SKILL_DIRS: [&str; 3] = [".agents/skills", ".claude/skills", ".codex/skills"];

/// Whether a skill lives at user-global scope or inside one project.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillScope {
    Global,
    Project,
}

impl SkillScope {
    fn prefix(self) -> &'static str {
        match self {
            Self::Global => "global",
            Self::Project => "project",
        }
    }
}

/// One filesystem root searched for `SKILL.md` files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkillRoot {
    pub scope: SkillScope,
    pub label: String,
    pub path: PathBuf,
}

/// Parsed representation of a single `SKILL.md` document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedSkill {
    pub name: Option<String>,
    pub description: Option<String>,
    pub body: String,
}

/// Discovered skill metadata returned by discovery and `GET /skills`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillRecord {
    pub id: String,
    pub name: String,
    pub description: String,
    pub scope: SkillScope,
    pub source_label: String,
    pub path: PathBuf,
    pub enabled: bool,
    pub body_preview: String,
}

/// Persisted enable/disable preferences stored in `<data_dir>/skills-state.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillsStateFile {
    #[serde(default)]
    pub global_disabled: BTreeSet<String>,
    #[serde(default)]
    pub project_overrides: BTreeMap<String, BTreeMap<String, bool>>,
}

impl SkillsStateFile {
    /// Loads `<data_dir>/skills-state.json`, returning defaults when absent.
    pub fn load(path: &Path) -> Result<Self, SkillsError> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let file = File::open(path)?;
        let mut raw = Vec::new();
        let mut limited = file.take(MAX_SKILL_FILE_BYTES.saturating_add(1));
        limited.read_to_end(&mut raw)?;
        if (raw.len() as u64) > MAX_SKILL_FILE_BYTES {
            return Err(SkillsError::InvalidInput(
                "skills-state.json exceeds size limit".into(),
            ));
        }
        let parsed: Self = serde_json::from_slice(&raw)?;
        Ok(parsed)
    }

    /// Saves state atomically with owner-only (`0o600`) permissions on Unix.
    pub fn save(&self, path: &Path) -> Result<(), SkillsError> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fsx::create_private_dir(parent)?;
            }
        }
        let bytes = serde_json::to_vec_pretty(self)?;
        fsx::write_private(path, &bytes)?;
        Ok(())
    }

    /// Resolves whether `skill_id` is enabled, applying any project override
    /// over the global default.
    pub fn is_enabled(&self, skill_id: &str, project_key: Option<&str>) -> bool {
        if let Some(key) = project_key {
            if let Some(overrides) = self.project_overrides.get(key) {
                if let Some(&value) = overrides.get(skill_id) {
                    return value;
                }
            }
        }
        !self.global_disabled.contains(skill_id)
    }

    /// Sets global or per-project enablement for `skill_id`.
    pub fn set_enabled(&mut self, skill_id: &str, enabled: bool, project_key: Option<&str>) {
        if let Some(key) = project_key {
            self.project_overrides
                .entry(key.to_owned())
                .or_default()
                .insert(skill_id.to_owned(), enabled);
        } else if enabled {
            self.global_disabled.remove(skill_id);
        } else {
            self.global_disabled.insert(skill_id.to_owned());
        }
    }
}

/// Errors produced by skill discovery or state persistence.
#[derive(Debug, thiserror::Error)]
pub enum SkillsError {
    #[error("invalid skills request: {0}")]
    InvalidInput(String),
    #[error("skills io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("skills json error: {0}")]
    Json(#[from] serde_json::Error),
}

/// Builds the standard global and project skill roots for a home folder,
/// optional project folder, and any user-configured extra roots.
pub fn standard_roots(
    home_dir: Option<&Path>,
    project_dir: Option<&Path>,
    custom_roots: &[SkillRoot],
) -> Vec<SkillRoot> {
    let mut roots = Vec::new();
    if let Some(home) = home_dir {
        for rel in STANDARD_SKILL_DIRS {
            roots.push(SkillRoot {
                scope: SkillScope::Global,
                label: rel.to_owned(),
                path: home.join(rel),
            });
        }
    }
    if let Some(project) = project_dir {
        for rel in STANDARD_SKILL_DIRS {
            roots.push(SkillRoot {
                scope: SkillScope::Project,
                label: rel.to_owned(),
                path: project.join(rel),
            });
        }
    }
    roots.extend(custom_roots.iter().cloned());
    roots
}

/// Parses optional YAML-style `---` frontmatter (`name`, `description`) and
/// separates the Markdown body.
pub fn parse_skill_markdown(raw: &str) -> ParsedSkill {
    let normalized = raw.replace("\r\n", "\n");
    let stripped = normalized.strip_prefix('\u{feff}').unwrap_or(&normalized);
    let mut lines = stripped.lines();
    let Some(first) = lines.next() else {
        return ParsedSkill {
            name: None,
            description: None,
            body: String::new(),
        };
    };
    if first.trim() != "---" {
        return ParsedSkill {
            name: None,
            description: None,
            body: stripped.trim().to_owned(),
        };
    }

    let mut fm_lines = Vec::new();
    let mut found_end = false;
    let mut body_lines = Vec::new();
    for line in lines {
        if !found_end {
            if line.trim() == "---" {
                found_end = true;
            } else {
                fm_lines.push(line);
            }
        } else {
            body_lines.push(line);
        }
    }

    if !found_end {
        return ParsedSkill {
            name: None,
            description: None,
            body: stripped.trim().to_owned(),
        };
    }

    let mut name = None;
    let mut description = None;
    let mut current_key: Option<&'static str> = None;

    for line in fm_lines {
        if let Some(key) = current_key {
            let is_continuation = line.starts_with(' ') || line.starts_with('\t');
            if is_continuation {
                let extra = line.trim();
                if !extra.is_empty() && key == "description" {
                    let target = description.get_or_insert_with(String::new);
                    if !target.is_empty() {
                        target.push(' ');
                    }
                    target.push_str(extra);
                }
                continue;
            }
            current_key = None;
        }
        let Some((raw_key, raw_val)) = line.split_once(':') else {
            continue;
        };
        let key = raw_key.trim().to_ascii_lowercase();
        let val = unquote_yaml_scalar(raw_val.trim());
        match key.as_str() {
            "name" => {
                if !val.is_empty() {
                    name = Some(val);
                }
                current_key = Some("name");
            }
            "description" => {
                if val == ">" || val == "|" || val == ">-" || val == "|-" {
                    description = Some(String::new());
                } else if !val.is_empty() {
                    description = Some(val);
                }
                current_key = Some("description");
            }
            _ => {}
        }
    }

    let description = description
        .map(|d| d.trim().to_owned())
        .filter(|d| !d.is_empty());

    ParsedSkill {
        name,
        description,
        body: body_lines.join("\n").trim().to_owned(),
    }
}

fn unquote_yaml_scalar(value: &str) -> String {
    if value.len() >= 2
        && ((value.starts_with('"') && value.ends_with('"'))
            || (value.starts_with('\'') && value.ends_with('\'')))
    {
        value[1..value.len() - 1].trim().to_owned()
    } else {
        value.to_owned()
    }
}

/// Discovers `SKILL.md` files under `roots` without following symlinked
/// directories, returning records plus full bodies keyed by skill id.
pub fn discover_skills(
    roots: &[SkillRoot],
    state: &SkillsStateFile,
    project_key: Option<&str>,
) -> (Vec<SkillRecord>, HashMap<String, String>) {
    let mut records = Vec::new();
    let mut bodies = HashMap::new();
    let mut seen_ids = BTreeSet::new();

    for root in roots {
        if records.len() >= MAX_DISCOVERED_SKILLS {
            break;
        }
        let Ok(meta) = fs::symlink_metadata(&root.path) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.is_dir() {
            continue;
        }
        scan_skill_dir(
            &root.path,
            root,
            0,
            state,
            project_key,
            &mut seen_ids,
            &mut records,
            &mut bodies,
        );
    }

    records.sort_by(|a, b| {
        a.scope
            .cmp(&b.scope)
            .then_with(|| {
                a.name
                    .to_ascii_lowercase()
                    .cmp(&b.name.to_ascii_lowercase())
            })
            .then_with(|| a.id.cmp(&b.id))
    });
    (records, bodies)
}

#[allow(clippy::too_many_arguments)]
fn scan_skill_dir(
    dir: &Path,
    root: &SkillRoot,
    depth: usize,
    state: &SkillsStateFile,
    project_key: Option<&str>,
    seen_ids: &mut BTreeSet<String>,
    records: &mut Vec<SkillRecord>,
    bodies: &mut HashMap<String, String>,
) {
    if depth > MAX_SCAN_DEPTH || records.len() >= MAX_DISCOVERED_SKILLS {
        return;
    }

    let skill_file = dir.join("SKILL.md");
    if let Ok(meta) = fs::symlink_metadata(&skill_file) {
        if !meta.file_type().is_symlink() && meta.is_file() {
            if let Some(raw) = read_bounded_utf8(&skill_file, MAX_SKILL_FILE_BYTES) {
                let parsed = parse_skill_markdown(&raw);
                let folder_name = dir
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("skill")
                    .to_owned();
                let name = parsed.name.unwrap_or_else(|| folder_name.clone());
                let slug = slugify(&name);
                let mut id = format!("{}:{slug}", root.scope.prefix());
                if seen_ids.contains(&id) {
                    let disambig = slugify(&root.label);
                    id = format!("{}:{slug}-{disambig}", root.scope.prefix());
                }
                if seen_ids.insert(id.clone()) {
                    let description = parsed
                        .description
                        .unwrap_or_else(|| first_line_preview(&parsed.body, 160));
                    let body_preview = first_line_preview(&parsed.body, 220);
                    let enabled = state.is_enabled(&id, project_key);
                    records.push(SkillRecord {
                        id: id.clone(),
                        name,
                        description,
                        scope: root.scope,
                        source_label: root.label.clone(),
                        path: skill_file,
                        enabled,
                        body_preview,
                    });
                    bodies.insert(id, parsed.body);
                }
            }
            // Do not descend into sub-folders of a discovered skill folder.
            return;
        }
    }

    if depth == MAX_SCAN_DEPTH {
        return;
    }

    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut subdirs: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let path = entry.path();
            let meta = fs::symlink_metadata(&path).ok()?;
            if meta.file_type().is_symlink() || !meta.is_dir() {
                return None;
            }
            Some(path)
        })
        .collect();
    subdirs.sort();

    for sub in subdirs {
        if records.len() >= MAX_DISCOVERED_SKILLS {
            break;
        }
        scan_skill_dir(
            &sub,
            root,
            depth + 1,
            state,
            project_key,
            seen_ids,
            records,
            bodies,
        );
    }
}

fn read_bounded_utf8(path: &Path, max_bytes: u64) -> Option<String> {
    let file = File::open(path).ok()?;
    let mut buf = Vec::new();
    let mut limited = file.take(max_bytes.saturating_add(1));
    limited.read_to_end(&mut buf).ok()?;
    if (buf.len() as u64) > max_bytes {
        return None;
    }
    String::from_utf8(buf).ok()
}

fn slugify(input: &str) -> String {
    let mut slug = String::new();
    let mut prev_dash = false;
    for ch in input.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !slug.is_empty() {
            slug.push('-');
            prev_dash = true;
        }
    }
    let trimmed = slug.trim_matches('-');
    if trimmed.is_empty() {
        "skill".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn first_line_preview(body: &str, max_chars: usize) -> String {
    let line = body
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with('#'))
        .unwrap_or("");
    let mut out = String::new();
    for (idx, ch) in line.chars().enumerate() {
        if idx >= max_chars {
            out.push_str("...");
            break;
        }
        out.push(ch);
    }
    out
}

/// Formats enabled skills into a bounded Markdown brief section for Apps that
/// do not read skill folders natively. Returns `None` if no skills are enabled.
pub fn format_skills_brief(
    skills: &[SkillRecord],
    bodies: &HashMap<String, String>,
    max_total_bytes: usize,
) -> Option<String> {
    let enabled: Vec<&SkillRecord> = skills.iter().filter(|s| s.enabled).collect();
    if enabled.is_empty() {
        return None;
    }
    let budget = max_total_bytes.max(512);
    let mut out = String::from(
        "## Active Skills\n\nFollow these enabled project and user skills when relevant:\n",
    );

    for skill in enabled {
        let mut section = format!("\n### {} (`{}`)\n", skill.name, skill.id);
        if !skill.description.is_empty() {
            section.push_str(&format!("{}\n", skill.description));
        }
        if let Some(body) = bodies.get(&skill.id) {
            let trimmed = body.trim();
            if !trimmed.is_empty() {
                section.push('\n');
                section.push_str(trimmed);
                section.push('\n');
            }
        }

        if out.len().saturating_add(section.len()) > budget {
            let note = format!(
                "\n- `{}` ({}) omitted from inline brief due to size budget.\n",
                skill.name, skill.id
            );
            if out.len().saturating_add(note.len()) <= budget {
                out.push_str(&note);
            }
            continue;
        }
        out.push_str(&section);
    }
    Some(out)
}

/// Validates a skill id passed to `POST /skills/toggle`.
pub fn validate_skill_id(id: &str) -> Result<(), SkillsError> {
    let trimmed = id.trim();
    if trimmed.is_empty()
        || trimmed.len() > 160
        || trimmed.contains("..")
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.chars().any(|ch| ch.is_control())
    {
        return Err(SkillsError::InvalidInput("invalid skill id".into()));
    }
    Ok(())
}

/// Shared state for the standalone local-only `/skills` router.
#[derive(Clone)]
pub struct SkillsState {
    pub home_dir: Option<PathBuf>,
    pub state_path: PathBuf,
    pub custom_roots: Vec<SkillRoot>,
    lock: Arc<Mutex<()>>,
}

impl SkillsState {
    pub fn new(data_dir: &Path, home_dir: Option<PathBuf>) -> Self {
        Self {
            home_dir,
            state_path: data_dir.join("skills-state.json"),
            custom_roots: Vec::new(),
            lock: Arc::new(Mutex::new(())),
        }
    }

    pub fn with_custom_roots(mut self, roots: Vec<SkillRoot>) -> Self {
        self.custom_roots = roots;
        self
    }

    fn load_state(&self) -> Result<SkillsStateFile, SkillsError> {
        SkillsStateFile::load(&self.state_path)
    }

    fn list(
        &self,
        project: Option<&Path>,
        scope_filter: Option<SkillScope>,
    ) -> Result<Vec<SkillRecord>, SkillsError> {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let state = self.load_state()?;
        let project_key = project.map(normalize_project_key);
        let roots = standard_roots(self.home_dir.as_deref(), project, &self.custom_roots);
        let (mut records, _) = discover_skills(&roots, &state, project_key.as_deref());
        if let Some(scope) = scope_filter {
            records.retain(|r| r.scope == scope);
        }
        Ok(records)
    }

    fn toggle(
        &self,
        id: &str,
        enabled: bool,
        project: Option<&Path>,
    ) -> Result<Option<SkillRecord>, SkillsError> {
        validate_skill_id(id)?;
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut state = self.load_state()?;
        let project_key = project.map(normalize_project_key);
        state.set_enabled(id.trim(), enabled, project_key.as_deref());
        state.save(&self.state_path)?;
        let roots = standard_roots(self.home_dir.as_deref(), project, &self.custom_roots);
        let (records, _) = discover_skills(&roots, &state, project_key.as_deref());
        Ok(records.into_iter().find(|r| r.id == id.trim()))
    }
}

fn normalize_project_key(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// Standalone local-console Axum router for `/skills` and `/skills/toggle`.
pub fn router(state: SkillsState) -> Router {
    Router::new()
        .route("/skills", get(handle_list_skills))
        .route(
            "/skills/toggle",
            post(handle_toggle_skill).layer(DefaultBodyLimit::max(MAX_SKILLS_HTTP_BODY_BYTES)),
        )
        .with_state(state)
}

#[derive(Deserialize)]
struct SkillsQuery {
    project: Option<String>,
    scope: Option<String>,
}

#[derive(Deserialize)]
struct ToggleSkillBody {
    id: String,
    enabled: bool,
    #[serde(default)]
    project: Option<String>,
}

async fn handle_list_skills(
    State(state): State<SkillsState>,
    Query(query): Query<SkillsQuery>,
) -> Response {
    let scope_filter = match query
        .scope
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        None | Some("all") => None,
        Some("global") => Some(SkillScope::Global),
        Some("project") => Some(SkillScope::Project),
        Some(_) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": "scope must be one of all, global, project" })),
            )
                .into_response();
        }
    };
    let project_path = query
        .project
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    if let Some(path) = &project_path {
        if path.to_string_lossy().contains('\0') {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": "project path must not contain NUL bytes" })),
            )
                .into_response();
        }
    }

    match state.list(project_path.as_deref(), scope_filter) {
        Ok(skills) => Json(json!({
            "project": query.project,
            "skills": skills,
        }))
        .into_response(),
        Err(err) => skills_error_response(err),
    }
}

async fn handle_toggle_skill(
    State(state): State<SkillsState>,
    Json(body): Json<ToggleSkillBody>,
) -> Response {
    let project_path = body
        .project
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    if let Some(path) = &project_path {
        if path.to_string_lossy().contains('\0') {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": "project path must not contain NUL bytes" })),
            )
                .into_response();
        }
    }

    match state.toggle(&body.id, body.enabled, project_path.as_deref()) {
        Ok(skill) => Json(json!({
            "id": body.id.trim(),
            "enabled": body.enabled,
            "project": body.project,
            "skill": skill,
        }))
        .into_response(),
        Err(err) => skills_error_response(err),
    }
}

fn skills_error_response(err: SkillsError) -> Response {
    let status = match err {
        SkillsError::InvalidInput(_) => StatusCode::BAD_REQUEST,
        SkillsError::Io(_) | SkillsError::Json(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    (status, Json(json!({ "error": err.to_string() }))).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use serde_json::Value;
    use tempfile::tempdir;
    use tower::ServiceExt;

    #[test]
    fn parses_frontmatter_and_handles_plain_markdown_skills() {
        let with_fm = "---\nname: \"release-check\"\ndescription: >\n  Verify release artifacts\n  before tagging.\n---\n# Steps\nRun tests first.\n";
        let parsed = parse_skill_markdown(with_fm);
        assert_eq!(parsed.name.as_deref(), Some("release-check"));
        assert_eq!(
            parsed.description.as_deref(),
            Some("Verify release artifacts before tagging.")
        );
        assert!(parsed.body.contains("Run tests first."));

        let plain = "# No Frontmatter\nJust instructions here.";
        let parsed_plain = parse_skill_markdown(plain);
        assert!(parsed_plain.name.is_none());
        assert!(parsed_plain.description.is_none());
        assert!(parsed_plain.body.contains("Just instructions here."));
    }

    #[test]
    fn discovers_global_and_project_skills_and_formats_brief_within_budget() {
        let dir = tempdir().unwrap();
        let home = dir.path().join("home");
        let project = dir.path().join("repo");

        let g_skill = home.join(".agents/skills/code-review");
        fs::create_dir_all(&g_skill).unwrap();
        fs::write(
            g_skill.join("SKILL.md"),
            "---\nname: code-review\ndescription: Review diffs carefully.\n---\nCheck edge cases first.\n",
        )
        .unwrap();

        let p_skill = project.join(".claude/skills/deploy-safe");
        fs::create_dir_all(&p_skill).unwrap();
        fs::write(
            p_skill.join("SKILL.md"),
            "---\nname: deploy-safe\ndescription: Verify migrations.\n---\nRun dry-run migration.\n",
        )
        .unwrap();

        let mut state = SkillsStateFile::default();
        let roots = standard_roots(Some(&home), Some(&project), &[]);
        let project_key = normalize_project_key(&project);

        let (records, bodies) = discover_skills(&roots, &state, Some(&project_key));
        assert_eq!(records.len(), 2);
        assert!(records.iter().all(|r| r.enabled));

        let brief = format_skills_brief(&records, &bodies, 4096).unwrap();
        assert!(brief.contains("code-review"));
        assert!(brief.contains("deploy-safe"));
        assert!(brief.contains("Run dry-run migration."));

        // Disable the global skill for this project only and verify brief omits it.
        state.set_enabled("global:code-review", false, Some(&project_key));
        let (records2, bodies2) = discover_skills(&roots, &state, Some(&project_key));
        let brief2 = format_skills_brief(&records2, &bodies2, 4096).unwrap();
        assert!(!brief2.contains("code-review"));
        assert!(brief2.contains("deploy-safe"));
    }

    #[tokio::test]
    async fn router_lists_and_persists_skill_toggles() {
        let dir = tempdir().unwrap();
        let data_dir = dir.path().join("data");
        let home = dir.path().join("home");
        let project = dir.path().join("proj");

        let s_dir = home.join(".codex/skills/tdd");
        fs::create_dir_all(&s_dir).unwrap();
        fs::write(
            s_dir.join("SKILL.md"),
            "---\nname: tdd\ndescription: Write failing tests first.\n---\nRed, green, refactor.\n",
        )
        .unwrap();

        let app = router(SkillsState::new(&data_dir, Some(home)));

        let list_req = Request::builder()
            .uri("/skills?scope=global")
            .body(Body::empty())
            .unwrap();
        let list_res = app.clone().oneshot(list_req).await.unwrap();
        assert_eq!(list_res.status(), StatusCode::OK);
        let list_bytes = axum::body::to_bytes(list_res.into_body(), 128 * 1024)
            .await
            .unwrap();
        let list_json: Value = serde_json::from_slice(&list_bytes).unwrap();
        assert_eq!(list_json["skills"].as_array().unwrap().len(), 1);
        assert_eq!(list_json["skills"][0]["enabled"], true);

        let toggle_req = Request::builder()
            .method("POST")
            .uri("/skills/toggle")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({
                    "id": "global:tdd",
                    "enabled": false,
                    "project": project.to_string_lossy()
                })
                .to_string(),
            ))
            .unwrap();
        let toggle_res = app.clone().oneshot(toggle_req).await.unwrap();
        assert_eq!(toggle_res.status(), StatusCode::OK);
        let toggle_bytes = axum::body::to_bytes(toggle_res.into_body(), 128 * 1024)
            .await
            .unwrap();
        let toggle_json: Value = serde_json::from_slice(&toggle_bytes).unwrap();
        assert_eq!(toggle_json["skill"]["enabled"], false);
        assert!(data_dir.join("skills-state.json").exists());

        // Reject invalid skill id containing traversal.
        let bad_req = Request::builder()
            .method("POST")
            .uri("/skills/toggle")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({ "id": "../escape", "enabled": false }).to_string(),
            ))
            .unwrap();
        let bad_res = app.oneshot(bad_req).await.unwrap();
        assert_eq!(bad_res.status(), StatusCode::BAD_REQUEST);
    }
}

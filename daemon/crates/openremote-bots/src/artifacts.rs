//! Typed Versioned Artifacts Store: 6 strict kinds (`document`, `slides`,
//! `dashboard`, `sheet`, `diagram`, `page`), `if_version` optimistic
//! concurrency, exact-match atomic `artifact_edit`, RFC 6902 `artifact_patch`,
//! version history/diff/restore, anchored comments, granular sharing, and
//! deterministic OOXML / HTML / Markdown export builders.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use thiserror::Error;
use uuid::Uuid;

use crate::model::now_ms;
use crate::store::write_atomic;

const ARTIFACTS_DIR: &str = "artifacts";

/// Supported first-class Artifact kinds.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactKind {
    Document,
    Slides,
    Dashboard,
    Sheet,
    Diagram,
    Page,
}

impl ArtifactKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Document => "document",
            Self::Slides => "slides",
            Self::Dashboard => "dashboard",
            Self::Sheet => "sheet",
            Self::Diagram => "diagram",
            Self::Page => "page",
        }
    }

    /// What `content` holds for this kind, in the words a refusal gives: an
    /// agent that guessed wrong has it right the next time.
    pub fn shape(self) -> &'static str {
        match self {
            Self::Document => "{markdown}",
            Self::Slides => {
                "{slides: [{layout: title|section|content|two-column|comparison|metrics|chart|image|quote|blank, title?, subtitle?, body?, bullets?: [text], metrics?: [{label, value}], chart?: {labels, series: [{name, values}]}, notes?}]}"
            }
            Self::Dashboard => {
                "{datasets: {name: [{label, value}]}, widgets: [{title, kind: chart|table|metric, dataset?, value?, columns?, chart?: {labels, series: [{name, values}]}}]}"
            }
            Self::Sheet => "{sheets: [{name, columns: [text], rows: [[cell]]}]}",
            Self::Diagram => "{format: mermaid|svg, source}",
            Self::Page => "{files: {\"index.html\": text}, entry?}",
        }
    }

    /// The content as this kind holds it, where what was given can only mean
    /// one thing: a document's or a page's text on its own.
    pub fn content_from(self, content: Value) -> Value {
        match (self, content) {
            (Self::Document, Value::String(text)) => serde_json::json!({ "markdown": text }),
            (Self::Page, Value::String(text)) => {
                serde_json::json!({ "files": { "index.html": text } })
            }
            (Self::Page, Value::Object(mut fields))
                if fields.len() == 1 && fields.get("html").is_some_and(Value::is_string) =>
            {
                let text = fields.remove("html");
                serde_json::json!({ "files": { "index.html": text } })
            }
            (_, content) => content,
        }
    }
}

/// Strict validation diagnostic carrying both human JSON-path and RFC 6901 pointer.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ValidationIssue {
    pub path: String,
    pub pointer: String,
    pub message: String,
}

/// Errors returned by `ArtifactStore`.
#[derive(Debug, Error)]
pub enum ArtifactError {
    #[error("artifact not found: {0}")]
    NotFound(String),
    #[error("version conflict: expected version {expected}, current version is {actual}")]
    VersionConflict { expected: u32, actual: u32 },
    #[error("validation failed: {0}")]
    Validation(String),
    #[error("exact edit failed for segment {index}: expected 1 match, found {matches}")]
    EditMatchError { index: usize, matches: usize },
    #[error("patch failed at op {index}: {detail}")]
    PatchError { index: usize, detail: String },
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
}

/// One exact substring replacement used by `artifact_edit`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ExactEditOp {
    pub old_text: String,
    pub new_text: String,
}

/// RFC 6902 JSON Patch operation (`add`, `replace`, `remove`).
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct JsonPatchOp {
    pub op: String,
    pub path: String,
    #[serde(default)]
    pub value: Option<Value>,
}

/// Artifact sharing visibility.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactVisibility {
    #[default]
    Private,
    People,
    Org,
    PublicLink,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ArtifactComment {
    pub id: String,
    pub author_id: String,
    pub body: String,
    pub created_at_ms: i64,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ArtifactCommentThread {
    pub id: String,
    pub anchor: String, // e.g. "slide:2", "cell:B4", "heading:Summary"
    pub resolved: bool,
    pub comments: Vec<ArtifactComment>,
    pub created_at_ms: i64,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ArtifactVersionMeta {
    pub version: u32,
    pub author_id: String,
    pub summary: String,
    pub created_at_ms: i64,
}

/// Top-level Artifact metadata record.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ArtifactMeta {
    pub id: String,
    pub kind: ArtifactKind,
    pub title: String,
    pub owner_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    pub current_version: u32,
    pub pinned: bool,
    pub visibility: ArtifactVisibility,
    #[serde(default)]
    pub shared_people: Vec<String>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

/// Full hydrated Artifact returned to API and tools.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ArtifactBundle {
    pub meta: ArtifactMeta,
    pub content: Value,
    pub versions: Vec<ArtifactVersionMeta>,
    pub comment_threads: Vec<ArtifactCommentThread>,
}

const VALID_SLIDE_LAYOUTS: &[&str] = &[
    "title",
    "section",
    "content",
    "two-column",
    "comparison",
    "metrics",
    "chart",
    "image",
    "quote",
    "blank",
];

/// Strict schema validator for all 6 typed artifact kinds returning actionable
/// JSON-path + RFC 6901 pointer diagnostics (zero silent typos).
pub fn validate_artifact_content(kind: ArtifactKind, content: &Value) -> Vec<ValidationIssue> {
    let mut issues = Vec::new();
    let Some(obj) = content.as_object() else {
        issues.push(ValidationIssue {
            path: "$".to_string(),
            pointer: "".to_string(),
            message: "artifact content must be a JSON object".to_string(),
        });
        return issues;
    };

    if let Some(theme) = obj.get("theme") {
        validate_theme_override(theme, &mut issues);
    }

    match kind {
        ArtifactKind::Document => {
            check_allowed_keys(obj, &["markdown", "theme"], "$", "", &mut issues);
            match obj.get("markdown").and_then(Value::as_str) {
                Some(md) if !md.trim().is_empty() => {}
                _ => issues.push(ValidationIssue {
                    path: "markdown".to_string(),
                    pointer: "/markdown".to_string(),
                    message: "document requires a non-empty 'markdown' string".to_string(),
                }),
            }
        }
        ArtifactKind::Slides => {
            check_allowed_keys(obj, &["slides", "theme"], "$", "", &mut issues);
            match obj.get("slides").and_then(Value::as_array) {
                Some(slides) if !slides.is_empty() => {
                    for (i, slide) in slides.iter().enumerate() {
                        let p = format!("slides[{i}]");
                        let ptr = format!("/slides/{i}");
                        let Some(sobj) = slide.as_object() else {
                            issues.push(ValidationIssue {
                                path: p,
                                pointer: ptr,
                                message: "slide must be an object".to_string(),
                            });
                            continue;
                        };
                        check_allowed_keys(
                            sobj,
                            &[
                                "id", "layout", "title", "subtitle", "body", "bullets", "notes",
                                "chart", "metrics",
                            ],
                            &p,
                            &ptr,
                            &mut issues,
                        );
                        match sobj.get("layout").and_then(Value::as_str) {
                            Some(l) if VALID_SLIDE_LAYOUTS.contains(&l) => {}
                            Some(l) => issues.push(ValidationIssue {
                                path: format!("{p}.layout"),
                                pointer: format!("{ptr}/layout"),
                                message: format!("unknown slide layout '{l}'"),
                            }),
                            None => issues.push(ValidationIssue {
                                path: format!("{p}.layout"),
                                pointer: format!("{ptr}/layout"),
                                message: "slide requires a valid 'layout'".to_string(),
                            }),
                        }
                        if let Some(chart) = sobj.get("chart") {
                            validate_chart_spec(
                                chart,
                                &format!("{p}.chart"),
                                &format!("{ptr}/chart"),
                                &mut issues,
                            );
                        }
                    }
                }
                _ => issues.push(ValidationIssue {
                    path: "slides".to_string(),
                    pointer: "/slides".to_string(),
                    message: "slides artifact requires a non-empty 'slides' array".to_string(),
                }),
            }
        }
        ArtifactKind::Dashboard => {
            check_allowed_keys(
                obj,
                &["datasets", "widgets", "filters", "theme"],
                "$",
                "",
                &mut issues,
            );
            let mut dataset_names = BTreeSet::new();
            if let Some(ds) = obj.get("datasets").and_then(Value::as_object) {
                for (name, _) in ds {
                    dataset_names.insert(name.clone());
                }
            } else {
                issues.push(ValidationIssue {
                    path: "datasets".to_string(),
                    pointer: "/datasets".to_string(),
                    message: "dashboard requires a 'datasets' object".to_string(),
                });
            }
            match obj.get("widgets").and_then(Value::as_array) {
                Some(widgets) if !widgets.is_empty() => {
                    for (i, w) in widgets.iter().enumerate() {
                        let p = format!("widgets[{i}]");
                        let ptr = format!("/widgets/{i}");
                        let Some(wobj) = w.as_object() else {
                            issues.push(ValidationIssue {
                                path: p,
                                pointer: ptr,
                                message: "widget must be an object".to_string(),
                            });
                            continue;
                        };
                        check_allowed_keys(
                            wobj,
                            &[
                                "id", "title", "kind", "dataset", "span", "chart", "value",
                                "columns",
                            ],
                            &p,
                            &ptr,
                            &mut issues,
                        );
                        if let Some(ds_ref) = wobj.get("dataset").and_then(Value::as_str) {
                            if !dataset_names.contains(ds_ref) {
                                issues.push(ValidationIssue {
                                    path: format!("{p}.dataset"),
                                    pointer: format!("{ptr}/dataset"),
                                    message: format!("references unknown dataset '{ds_ref}'"),
                                });
                            }
                        }
                        if let Some(chart) = wobj.get("chart") {
                            validate_chart_spec(
                                chart,
                                &format!("{p}.chart"),
                                &format!("{ptr}/chart"),
                                &mut issues,
                            );
                        }
                    }
                }
                _ => issues.push(ValidationIssue {
                    path: "widgets".to_string(),
                    pointer: "/widgets".to_string(),
                    message: "dashboard requires a non-empty 'widgets' array".to_string(),
                }),
            }
        }
        ArtifactKind::Sheet => {
            check_allowed_keys(obj, &["sheets", "theme"], "$", "", &mut issues);
            match obj.get("sheets").and_then(Value::as_array) {
                Some(tabs) if !tabs.is_empty() => {
                    let mut seen_names = BTreeSet::new();
                    for (i, tab) in tabs.iter().enumerate() {
                        let p = format!("sheets[{i}]");
                        let ptr = format!("/sheets/{i}");
                        let Some(tobj) = tab.as_object() else {
                            issues.push(ValidationIssue {
                                path: p,
                                pointer: ptr,
                                message: "sheet tab must be an object".to_string(),
                            });
                            continue;
                        };
                        check_allowed_keys(
                            tobj,
                            &["name", "columns", "rows"],
                            &p,
                            &ptr,
                            &mut issues,
                        );
                        match tobj.get("name").and_then(Value::as_str) {
                            Some(name) => {
                                let clean = name.trim();
                                if clean.is_empty()
                                    || clean.chars().count() > 31
                                    || clean.contains(['[', ']', ':', '*', '?', '/', '\\'])
                                {
                                    issues.push(ValidationIssue {
                                        path: format!("{p}.name"),
                                        pointer: format!("{ptr}/name"),
                                        message: format!(
                                            "sheet name '{name}' must be 1..=31 Excel-safe chars without []:*?/\\"
                                        ),
                                    });
                                } else if !seen_names.insert(clean.to_ascii_lowercase()) {
                                    issues.push(ValidationIssue {
                                        path: format!("{p}.name"),
                                        pointer: format!("{ptr}/name"),
                                        message: format!("duplicate sheet tab name '{name}'"),
                                    });
                                }
                            }
                            None => issues.push(ValidationIssue {
                                path: format!("{p}.name"),
                                pointer: format!("{ptr}/name"),
                                message: "sheet tab requires a 'name'".to_string(),
                            }),
                        }
                    }
                }
                _ => issues.push(ValidationIssue {
                    path: "sheets".to_string(),
                    pointer: "/sheets".to_string(),
                    message: "sheet artifact requires a non-empty 'sheets' array".to_string(),
                }),
            }
        }
        ArtifactKind::Diagram => {
            check_allowed_keys(obj, &["format", "source", "theme"], "$", "", &mut issues);
            let fmt = obj.get("format").and_then(Value::as_str).unwrap_or("");
            if fmt != "mermaid" && fmt != "svg" {
                issues.push(ValidationIssue {
                    path: "format".to_string(),
                    pointer: "/format".to_string(),
                    message: "diagram 'format' must be 'mermaid' or 'svg'".to_string(),
                });
            }
            match obj.get("source").and_then(Value::as_str) {
                Some(src) if !src.trim().is_empty() => {
                    if fmt == "svg" && src.to_ascii_lowercase().contains("<script") {
                        issues.push(ValidationIssue {
                            path: "source".to_string(),
                            pointer: "/source".to_string(),
                            message: "SVG diagram must not contain <script> tags".to_string(),
                        });
                    }
                }
                _ => issues.push(ValidationIssue {
                    path: "source".to_string(),
                    pointer: "/source".to_string(),
                    message: "diagram requires non-empty 'source'".to_string(),
                }),
            }
        }
        ArtifactKind::Page => {
            check_allowed_keys(
                obj,
                &["entry", "files", "packages", "theme"],
                "$",
                "",
                &mut issues,
            );
            match obj.get("files").and_then(Value::as_object) {
                Some(files) if !files.is_empty() => {
                    for (path, body) in files {
                        if path.starts_with('/')
                            || path.starts_with('\\')
                            || path.contains("..")
                            || path.trim().is_empty()
                        {
                            issues.push(ValidationIssue {
                                path: format!("files.{path}"),
                                pointer: format!("/files/{}", escape_json_pointer(path)),
                                message: format!(
                                    "page file path '{path}' must be a safe relative path without '..'"
                                ),
                            });
                        }
                        if !body.is_string() {
                            issues.push(ValidationIssue {
                                path: format!("files.{path}"),
                                pointer: format!("/files/{}", escape_json_pointer(path)),
                                message: "page file content must be a string".to_string(),
                            });
                        }
                    }
                }
                _ => issues.push(ValidationIssue {
                    path: "files".to_string(),
                    pointer: "/files".to_string(),
                    message: "page artifact requires a non-empty 'files' map".to_string(),
                }),
            }
            if let Some(pkgs) = obj.get("packages").and_then(Value::as_object) {
                for (pkg, ver) in pkgs {
                    let ok = ver.as_str().is_some_and(is_exact_semver);
                    if !ok {
                        issues.push(ValidationIssue {
                            path: format!("packages.{pkg}"),
                            pointer: format!("/packages/{}", escape_json_pointer(pkg)),
                            message: format!(
                                "package '{pkg}' must pin an exact x.y.z version (no ^, ~, *, or ranges)"
                            ),
                        });
                    }
                }
            }
        }
    }

    issues
}

fn check_allowed_keys(
    obj: &Map<String, Value>,
    allowed: &[&str],
    path: &str,
    pointer: &str,
    issues: &mut Vec<ValidationIssue>,
) {
    for key in obj.keys() {
        if !allowed.contains(&key.as_str()) {
            issues.push(ValidationIssue {
                path: path.to_string(),
                pointer: pointer.to_string(),
                message: format!("has a field this kind doesn't take: {key}"),
            });
        }
    }
}

fn validate_theme_override(theme: &Value, issues: &mut Vec<ValidationIssue>) {
    let Some(obj) = theme.as_object() else {
        issues.push(ValidationIssue {
            path: "theme".to_string(),
            pointer: "/theme".to_string(),
            message: "theme must be an object".to_string(),
        });
        return;
    };
    for (k, v) in obj {
        if let Some(s) = v.as_str() {
            let lower = s.to_ascii_lowercase();
            if lower.contains("url(")
                || lower.contains(';')
                || lower.contains('{')
                || lower.contains('}')
            {
                issues.push(ValidationIssue {
                    path: format!("theme.{k}"),
                    pointer: format!("/theme/{k}"),
                    message: format!("theme value for '{k}' contains unsafe CSS characters"),
                });
            }
        }
    }
}

fn validate_chart_spec(
    chart: &Value,
    path: &str,
    pointer: &str,
    issues: &mut Vec<ValidationIssue>,
) {
    let Some(obj) = chart.as_object() else {
        issues.push(ValidationIssue {
            path: path.to_string(),
            pointer: pointer.to_string(),
            message: "chart must be an object".to_string(),
        });
        return;
    };
    let labels_len = obj
        .get("labels")
        .and_then(Value::as_array)
        .map(Vec::len)
        .unwrap_or(0);
    if let Some(series) = obj.get("series").and_then(Value::as_array) {
        for (i, s) in series.iter().enumerate() {
            if let Some(vals) = s.get("values").and_then(Value::as_array) {
                if vals.len() != labels_len {
                    issues.push(ValidationIssue {
                        path: format!("{path}.series[{i}].values"),
                        pointer: format!("{pointer}/series/{i}/values"),
                        message: format!(
                            "series values length ({}) does not match labels length ({labels_len})",
                            vals.len()
                        ),
                    });
                }
            }
        }
    }
}

fn is_exact_semver(raw: &str) -> bool {
    let parts: Vec<&str> = raw.trim().split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

fn escape_json_pointer(seg: &str) -> String {
    seg.replace('~', "~0").replace('/', "~1")
}

/// File-first versioned Artifacts Store rooted at `<data_dir>/artifacts/`.
#[derive(Clone, Debug)]
pub struct ArtifactStore {
    root: PathBuf,
}

impl ArtifactStore {
    pub fn in_data_dir(data_dir: impl AsRef<Path>) -> Self {
        Self {
            root: data_dir.as_ref().join(ARTIFACTS_DIR),
        }
    }

    fn artifact_dir(&self, id: &str) -> Result<PathBuf, ArtifactError> {
        if id.is_empty() || id.contains(['/', '\\']) || id.contains("..") {
            return Err(ArtifactError::NotFound(id.to_string()));
        }
        Ok(self.root.join(id))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn create(
        &self,
        kind: ArtifactKind,
        title: impl Into<String>,
        owner_id: impl Into<String>,
        bot_id: Option<String>,
        session_id: Option<String>,
        content: Value,
    ) -> Result<ArtifactBundle, ArtifactError> {
        let content = kind.content_from(content);
        let issues = validate_artifact_content(kind, &content);
        if !issues.is_empty() {
            return Err(ArtifactError::Validation(format!(
                "{}\nThe content of a {} is {}.",
                format_issues(&issues),
                kind.as_str(),
                kind.shape()
            )));
        }
        let id = format!("art-{}", Uuid::new_v4().simple());
        let dir = self.artifact_dir(&id)?;
        let now = now_ms();
        let owner = owner_id.into();
        let meta = ArtifactMeta {
            id: id.clone(),
            kind,
            title: title.into().trim().to_string(),
            owner_id: owner.clone(),
            bot_id,
            session_id,
            current_version: 1,
            pinned: false,
            visibility: ArtifactVisibility::Private,
            shared_people: Vec::new(),
            created_at_ms: now,
            updated_at_ms: now,
        };
        let versions = vec![ArtifactVersionMeta {
            version: 1,
            author_id: owner,
            summary: "Initial version".to_string(),
            created_at_ms: now,
        }];
        write_json_file(&dir.join("meta.json"), &meta)?;
        write_json_file(&dir.join("versions").join("1.json"), &content)?;
        write_json_file(&dir.join("versions.json"), &versions)?;
        write_json_file(
            &dir.join("comments.json"),
            &Vec::<ArtifactCommentThread>::new(),
        )?;

        Ok(ArtifactBundle {
            meta,
            content,
            versions,
            comment_threads: Vec::new(),
        })
    }

    pub fn list(&self) -> Result<Vec<ArtifactMeta>, ArtifactError> {
        if !self.root.exists() {
            return Ok(Vec::new());
        }
        let mut items = Vec::new();
        for entry in fs::read_dir(&self.root)? {
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                continue;
            }
            let meta_path = entry.path().join("meta.json");
            if meta_path.is_file() {
                if let Ok(raw) = fs::read_to_string(&meta_path) {
                    if let Ok(meta) = serde_json::from_str::<ArtifactMeta>(&raw) {
                        items.push(meta);
                    }
                }
            }
        }
        items.sort_by_key(|a| std::cmp::Reverse(a.updated_at_ms));
        Ok(items)
    }

    pub fn get(&self, id: &str) -> Result<ArtifactBundle, ArtifactError> {
        let dir = self.artifact_dir(id)?;
        let meta = read_meta(&dir)?;
        let content = self.get_version(id, meta.current_version)?;
        let versions: Vec<ArtifactVersionMeta> = read_json_or_default(&dir.join("versions.json"))?;
        let comment_threads: Vec<ArtifactCommentThread> =
            read_json_or_default(&dir.join("comments.json"))?;
        Ok(ArtifactBundle {
            meta,
            content,
            versions,
            comment_threads,
        })
    }

    pub fn get_version(&self, id: &str, version: u32) -> Result<Value, ArtifactError> {
        let dir = self.artifact_dir(id)?;
        let path = dir.join("versions").join(format!("{version}.json"));
        let raw = fs::read_to_string(&path)
            .map_err(|_| ArtifactError::NotFound(format!("{id}@v{version}")))?;
        Ok(serde_json::from_str(&raw)?)
    }

    pub fn rewrite(
        &self,
        id: &str,
        if_version: u32,
        author_id: &str,
        summary: &str,
        new_content: Value,
    ) -> Result<ArtifactBundle, ArtifactError> {
        let dir = self.artifact_dir(id)?;
        let mut meta = read_meta(&dir)?;
        if meta.current_version != if_version {
            return Err(ArtifactError::VersionConflict {
                expected: if_version,
                actual: meta.current_version,
            });
        }
        let issues = validate_artifact_content(meta.kind, &new_content);
        if !issues.is_empty() {
            return Err(ArtifactError::Validation(format_issues(&issues)));
        }
        let next_v = meta.current_version + 1;
        let now = now_ms();
        meta.current_version = next_v;
        meta.updated_at_ms = now;
        let mut versions: Vec<ArtifactVersionMeta> =
            read_json_or_default(&dir.join("versions.json"))?;
        versions.push(ArtifactVersionMeta {
            version: next_v,
            author_id: author_id.to_string(),
            summary: summary.to_string(),
            created_at_ms: now,
        });
        write_json_file(
            &dir.join("versions").join(format!("{next_v}.json")),
            &new_content,
        )?;
        write_json_file(&dir.join("versions.json"), &versions)?;
        write_json_file(&dir.join("meta.json"), &meta)?;
        self.get(id)
    }

    /// Atomic all-or-nothing exact single-match substring edit over serialized artifact content.
    pub fn edit(
        &self,
        id: &str,
        if_version: u32,
        author_id: &str,
        edits: &[ExactEditOp],
    ) -> Result<ArtifactBundle, ArtifactError> {
        let bundle = self.get(id)?;
        if bundle.meta.current_version != if_version {
            return Err(ArtifactError::VersionConflict {
                expected: if_version,
                actual: bundle.meta.current_version,
            });
        }
        // For Document artifacts, apply edits directly to the markdown string; for structured kinds, apply to pretty JSON.
        let new_content = if bundle.meta.kind == ArtifactKind::Document {
            let mut md = bundle
                .content
                .get("markdown")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            for (idx, op) in edits.iter().enumerate() {
                let count = if op.old_text.is_empty() {
                    0
                } else {
                    md.matches(&op.old_text).count()
                };
                if count != 1 {
                    return Err(ArtifactError::EditMatchError {
                        index: idx,
                        matches: count,
                    });
                }
                md = md.replacen(&op.old_text, &op.new_text, 1);
            }
            let mut next = bundle.content.clone();
            if let Some(obj) = next.as_object_mut() {
                obj.insert("markdown".to_string(), Value::String(md));
            }
            next
        } else {
            let mut text = serde_json::to_string_pretty(&bundle.content)?;
            for (idx, op) in edits.iter().enumerate() {
                let count = if op.old_text.is_empty() {
                    0
                } else {
                    text.matches(&op.old_text).count()
                };
                if count != 1 {
                    return Err(ArtifactError::EditMatchError {
                        index: idx,
                        matches: count,
                    });
                }
                text = text.replacen(&op.old_text, &op.new_text, 1);
            }
            serde_json::from_str::<Value>(&text)?
        };

        self.rewrite(
            id,
            if_version,
            author_id,
            &format!("Applied {} exact edit(s)", edits.len()),
            new_content,
        )
    }

    /// Applies RFC 6902 JSON Patch (`add`, `replace`, `remove`) atomically with `if_version`.
    pub fn patch(
        &self,
        id: &str,
        if_version: u32,
        author_id: &str,
        ops: &[JsonPatchOp],
    ) -> Result<ArtifactBundle, ArtifactError> {
        let bundle = self.get(id)?;
        if bundle.meta.current_version != if_version {
            return Err(ArtifactError::VersionConflict {
                expected: if_version,
                actual: bundle.meta.current_version,
            });
        }
        let mut doc = bundle.content.clone();
        for (idx, op) in ops.iter().enumerate() {
            apply_json_patch_op(&mut doc, op, idx)?;
        }
        self.rewrite(
            id,
            if_version,
            author_id,
            &format!("Applied {} patch op(s)", ops.len()),
            doc,
        )
    }

    pub fn restore(
        &self,
        id: &str,
        if_version: u32,
        target_version: u32,
        author_id: &str,
    ) -> Result<ArtifactBundle, ArtifactError> {
        let old = self.get_version(id, target_version)?;
        self.rewrite(
            id,
            if_version,
            author_id,
            &format!("Restored version {target_version}"),
            old,
        )
    }

    pub fn rename(
        &self,
        id: &str,
        title: &str,
        pinned: Option<bool>,
    ) -> Result<ArtifactMeta, ArtifactError> {
        let dir = self.artifact_dir(id)?;
        let mut meta = read_meta(&dir)?;
        if !title.trim().is_empty() {
            meta.title = title.trim().to_string();
        }
        if let Some(p) = pinned {
            meta.pinned = p;
        }
        meta.updated_at_ms = now_ms();
        write_json_file(&dir.join("meta.json"), &meta)?;
        Ok(meta)
    }

    pub fn add_comment_thread(
        &self,
        id: &str,
        anchor: impl Into<String>,
        author_id: impl Into<String>,
        body: impl Into<String>,
    ) -> Result<ArtifactCommentThread, ArtifactError> {
        let dir = self.artifact_dir(id)?;
        let _ = read_meta(&dir)?;
        let mut threads: Vec<ArtifactCommentThread> =
            read_json_or_default(&dir.join("comments.json"))?;
        let now = now_ms();
        let thread = ArtifactCommentThread {
            id: format!("ct-{}", Uuid::new_v4().simple()),
            anchor: anchor.into(),
            resolved: false,
            comments: vec![ArtifactComment {
                id: format!("cm-{}", Uuid::new_v4().simple()),
                author_id: author_id.into(),
                body: body.into().trim().to_string(),
                created_at_ms: now,
            }],
            created_at_ms: now,
        };
        threads.push(thread.clone());
        write_json_file(&dir.join("comments.json"), &threads)?;
        Ok(thread)
    }

    pub fn update_sharing(
        &self,
        id: &str,
        visibility: ArtifactVisibility,
        shared_people: Option<Vec<String>>,
    ) -> Result<ArtifactMeta, ArtifactError> {
        let dir = self.artifact_dir(id)?;
        let mut meta = read_meta(&dir)?;
        meta.visibility = visibility;
        if let Some(people) = shared_people {
            meta.shared_people = people;
        }
        meta.updated_at_ms = now_ms();
        write_json_file(&dir.join("meta.json"), &meta)?;
        Ok(meta)
    }

    pub fn delete(&self, id: &str) -> Result<bool, ArtifactError> {
        let dir = self.artifact_dir(id)?;
        if !dir.exists() {
            return Ok(false);
        }
        fs::remove_dir_all(dir)?;
        Ok(true)
    }
}

/// Generates pure-Rust OOXML internal archive entries (`path -> xml bytes`) for
/// `.xlsx` (preserving `=FORMULA` `<f>` nodes), `.docx`, or `.pptx` exports.
pub fn build_ooxml_entries(
    bundle: &ArtifactBundle,
    format: &str,
) -> Result<BTreeMap<String, Vec<u8>>, ArtifactError> {
    let mut entries = BTreeMap::new();
    match format {
        "xlsx" => {
            let sheets = bundle
                .content
                .get("sheets")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_else(|| {
                    vec![serde_json::json!({
                        "name": "Sheet1",
                        "columns": ["Title"],
                        "rows": [[bundle.meta.title]]
                    })]
                });
            let mut sheet_overrides = String::new();
            let mut wb_sheets = String::new();
            let mut wb_rels = String::new();
            for (i, tab) in sheets.iter().enumerate() {
                let idx = i + 1;
                let name = xml_escape(tab.get("name").and_then(Value::as_str).unwrap_or("Sheet"));
                sheet_overrides.push_str(&format!(
                    "<Override PartName=\"/xl/worksheets/sheet{idx}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>"
                ));
                wb_sheets.push_str(&format!(
                    "<sheet name=\"{name}\" sheetId=\"{idx}\" r:id=\"rId{idx}\"/>"
                ));
                wb_rels.push_str(&format!(
                    "<Relationship Id=\"rId{idx}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet{idx}.xml\"/>"
                ));
                let mut rows_xml = String::new();
                let mut row_num = 1usize;
                if let Some(cols) = tab.get("columns").and_then(Value::as_array) {
                    rows_xml.push_str(&render_xlsx_row(row_num, cols));
                    row_num += 1;
                }
                if let Some(rows) = tab.get("rows").and_then(Value::as_array) {
                    for row in rows {
                        if let Some(cells) = row.as_array() {
                            rows_xml.push_str(&render_xlsx_row(row_num, cells));
                            row_num += 1;
                        }
                    }
                }
                let ws_xml = format!(
                    "<?xml version=\"1.0\" encoding=\"UTF-8\"?><worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><sheetData>{rows_xml}</sheetData></worksheet>"
                );
                entries.insert(format!("xl/worksheets/sheet{idx}.xml"), ws_xml.into_bytes());
            }
            entries.insert(
                "[Content_Types].xml".to_string(),
                format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/>{sheet_overrides}</Types>").into_bytes(),
            );
            entries.insert(
                "_rels/.rels".to_string(),
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"xl/workbook.xml\"/></Relationships>".as_bytes().to_vec(),
            );
            entries.insert(
                "xl/workbook.xml".to_string(),
                format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><sheets>{wb_sheets}</sheets></workbook>").into_bytes(),
            );
            entries.insert(
                "xl/_rels/workbook.xml.rels".to_string(),
                format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{wb_rels}</Relationships>").into_bytes(),
            );
        }
        "docx" => {
            let text = bundle
                .content
                .get("markdown")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| {
                    serde_json::to_string_pretty(&bundle.content).unwrap_or_default()
                });
            let mut paras = format!(
                "<w:p><w:r><w:t>{}</w:t></w:r></w:p>",
                xml_escape(&bundle.meta.title)
            );
            for line in text.lines() {
                paras.push_str(&format!(
                    "<w:p><w:r><w:t xml:space=\"preserve\">{}</w:t></w:r></w:p>",
                    xml_escape(line)
                ));
            }
            entries.insert(
                "[Content_Types].xml".to_string(),
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/></Types>".as_bytes().to_vec(),
            );
            entries.insert(
                "_rels/.rels".to_string(),
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/></Relationships>".as_bytes().to_vec(),
            );
            entries.insert(
                "word/document.xml".to_string(),
                format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body>{paras}</w:body></w:document>").into_bytes(),
            );
        }
        "pptx" => {
            let slides = bundle
                .content
                .get("slides")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_else(|| {
                    vec![serde_json::json!({ "title": bundle.meta.title, "body": "" })]
                });
            let mut overrides = String::new();
            let mut sld_ids = String::new();
            let mut rels = String::new();
            for (i, s) in slides.iter().enumerate() {
                let idx = i + 1;
                let title = xml_escape(s.get("title").and_then(Value::as_str).unwrap_or("Slide"));
                let body = xml_escape(s.get("body").and_then(Value::as_str).unwrap_or(""));
                overrides.push_str(&format!(
                    "<Override PartName=\"/ppt/slides/slide{idx}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slide+xml\"/>"
                ));
                sld_ids.push_str(&format!("<p:sldId id=\"{}\" r:id=\"rId{idx}\"/>", 256 + i));
                rels.push_str(&format!(
                    "<Relationship Id=\"rId{idx}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide\" Target=\"slides/slide{idx}.xml\"/>"
                ));
                let slide_xml = format!(
                    "<?xml version=\"1.0\" encoding=\"UTF-8\"?><p:sld xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><p:cSld><p:spTree><p:sp><p:txBody><a:p><a:r><a:t>{title}</a:t></a:r></a:p><a:p><a:r><a:t>{body}</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:sld>"
                );
                entries.insert(format!("ppt/slides/slide{idx}.xml"), slide_xml.into_bytes());
            }
            entries.insert(
                "[Content_Types].xml".to_string(),
                format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/ppt/presentation.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml\"/>{overrides}</Types>").into_bytes(),
            );
            entries.insert(
                "_rels/.rels".to_string(),
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"ppt/presentation.xml\"/></Relationships>".as_bytes().to_vec(),
            );
            entries.insert(
                "ppt/presentation.xml".to_string(),
                format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><p:presentation xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><p:sldIdLst>{sld_ids}</p:sldIdLst></p:presentation>").into_bytes(),
            );
            entries.insert(
                "ppt/_rels/presentation.xml.rels".to_string(),
                format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{rels}</Relationships>").into_bytes(),
            );
        }
        other => {
            return Err(ArtifactError::Validation(format!(
                "unsupported OOXML format '{other}'"
            )));
        }
    }
    Ok(entries)
}

fn render_xlsx_row(row_num: usize, cells: &[Value]) -> String {
    let mut xml = format!("<row r=\"{row_num}\">");
    for (col_idx, cell) in cells.iter().enumerate() {
        let col_ref = format!("{}{}", excel_col_name(col_idx), row_num);
        match cell {
            Value::Number(n) => xml.push_str(&format!("<c r=\"{col_ref}\"><v>{n}</v></c>")),
            Value::String(s) if s.starts_with('=') => {
                xml.push_str(&format!(
                    "<c r=\"{col_ref}\"><f>{}</f></c>",
                    xml_escape(&s[1..])
                ));
            }
            Value::String(s) => {
                xml.push_str(&format!(
                    "<c r=\"{col_ref}\" t=\"inlineStr\"><is><t>{}</t></is></c>",
                    xml_escape(s)
                ));
            }
            Value::Bool(b) => {
                xml.push_str(&format!(
                    "<c r=\"{col_ref}\" t=\"b\"><v>{}</v></c>",
                    if *b { 1 } else { 0 }
                ));
            }
            _ => {}
        }
    }
    xml.push_str("</row>");
    xml
}

fn excel_col_name(mut idx: usize) -> String {
    let mut out = String::new();
    loop {
        let rem = idx % 26;
        out.insert(0, (b'A' + rem as u8) as char);
        if idx < 26 {
            break;
        }
        idx = idx / 26 - 1;
    }
    out
}

fn xml_escape(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn apply_json_patch_op(
    doc: &mut Value,
    op: &JsonPatchOp,
    index: usize,
) -> Result<(), ArtifactError> {
    let pointer = op.path.trim();
    if !pointer.starts_with('/') {
        return Err(ArtifactError::PatchError {
            index,
            detail: format!("JSON pointer '{}' must start with '/'", op.path),
        });
    }
    let segments: Vec<String> = pointer[1..]
        .split('/')
        .map(|s| s.replace("~1", "/").replace("~0", "~"))
        .collect();
    let (last, parents) = segments
        .split_last()
        .ok_or_else(|| ArtifactError::PatchError {
            index,
            detail: "empty pointer".to_string(),
        })?;
    let mut cursor = doc;
    for seg in parents {
        cursor = match cursor {
            Value::Object(map) => map.get_mut(seg).ok_or_else(|| ArtifactError::PatchError {
                index,
                detail: format!("missing object key '{seg}'"),
            })?,
            Value::Array(arr) => {
                let idx = seg
                    .parse::<usize>()
                    .map_err(|_| ArtifactError::PatchError {
                        index,
                        detail: format!("invalid array index '{seg}'"),
                    })?;
                arr.get_mut(idx).ok_or_else(|| ArtifactError::PatchError {
                    index,
                    detail: format!("array index {idx} out of bounds"),
                })?
            }
            _ => {
                return Err(ArtifactError::PatchError {
                    index,
                    detail: format!("cannot traverse into non-container at '{seg}'"),
                });
            }
        };
    }

    match op.op.as_str() {
        "add" | "replace" => {
            let val = op.value.clone().ok_or_else(|| ArtifactError::PatchError {
                index,
                detail: format!("'{}' requires 'value'", op.op),
            })?;
            match cursor {
                Value::Object(map) => {
                    if op.op == "replace" && !map.contains_key(last) {
                        return Err(ArtifactError::PatchError {
                            index,
                            detail: format!("key '{last}' does not exist for replace"),
                        });
                    }
                    map.insert(last.clone(), val);
                }
                Value::Array(arr) => {
                    if last == "-" && op.op == "add" {
                        arr.push(val);
                    } else {
                        let idx = last
                            .parse::<usize>()
                            .map_err(|_| ArtifactError::PatchError {
                                index,
                                detail: format!("invalid array index '{last}'"),
                            })?;
                        if op.op == "replace" {
                            if idx >= arr.len() {
                                return Err(ArtifactError::PatchError {
                                    index,
                                    detail: format!("array index {idx} out of bounds"),
                                });
                            }
                            arr[idx] = val;
                        } else if idx <= arr.len() {
                            arr.insert(idx, val);
                        } else {
                            return Err(ArtifactError::PatchError {
                                index,
                                detail: format!("array index {idx} out of bounds"),
                            });
                        }
                    }
                }
                _ => {
                    return Err(ArtifactError::PatchError {
                        index,
                        detail: "parent is not a JSON container".to_string(),
                    });
                }
            }
        }
        "remove" => match cursor {
            Value::Object(map) => {
                if map.remove(last).is_none() {
                    return Err(ArtifactError::PatchError {
                        index,
                        detail: format!("missing key '{last}'"),
                    });
                }
            }
            Value::Array(arr) => {
                let idx = last
                    .parse::<usize>()
                    .map_err(|_| ArtifactError::PatchError {
                        index,
                        detail: format!("invalid array index '{last}'"),
                    })?;
                if idx >= arr.len() {
                    return Err(ArtifactError::PatchError {
                        index,
                        detail: format!("array index {idx} out of bounds"),
                    });
                }
                arr.remove(idx);
            }
            _ => {
                return Err(ArtifactError::PatchError {
                    index,
                    detail: "parent is not a JSON container".to_string(),
                });
            }
        },
        other => {
            return Err(ArtifactError::PatchError {
                index,
                detail: format!("unsupported patch op '{other}'"),
            });
        }
    }
    Ok(())
}

fn format_issues(issues: &[ValidationIssue]) -> String {
    issues
        .iter()
        .map(|i| format!("- {} ({}): {}", i.path, i.pointer, i.message))
        .collect::<Vec<_>>()
        .join("\n")
}

fn read_meta(dir: &Path) -> Result<ArtifactMeta, ArtifactError> {
    let raw = fs::read_to_string(dir.join("meta.json"))
        .map_err(|_| ArtifactError::NotFound(dir.display().to_string()))?;
    Ok(serde_json::from_str(&raw)?)
}

fn read_json_or_default<T: serde::de::DeserializeOwned + Default>(
    path: &Path,
) -> Result<T, ArtifactError> {
    match fs::read_to_string(path) {
        Ok(raw) => Ok(serde_json::from_str(&raw)?),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
        Err(err) => Err(ArtifactError::Io(err)),
    }
}

fn write_json_file<T: Serialize>(path: &Path, value: &T) -> Result<(), ArtifactError> {
    let mut encoded = serde_json::to_string_pretty(value)?;
    encoded.push('\n');
    write_atomic(path, encoded.as_bytes())?;
    Ok(())
}

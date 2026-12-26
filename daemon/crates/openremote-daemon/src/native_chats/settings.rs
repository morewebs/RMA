//! What another App's chat last ran with, in RMA's words, as its log says.
use super::provider::{AppKind, LogFile};
use super::{MAX_HISTORY_LINE, NativeChats, ReadError, tail};
use serde_json::Value;
use std::io::{BufReader, Seek, SeekFrom};
use std::sync::Arc;

/// The records looked at first: nearly every chat has its settings in them.
const NEWEST: usize = 400;

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub(crate) struct Settings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub permission_mode: Option<String>,
}

/// What was found in a log up to a record, so that only what it gains is read
/// the next time.
#[derive(Clone, Default)]
pub(super) struct Known {
    generation: String,
    next: u64,
    found: Settings,
    /// A record could not be read, and may have had what is not found.
    gaps: bool,
}

impl Settings {
    /// These, and where they say nothing, the older ones.
    fn or(self, older: Self) -> Self {
        Self {
            model: self.model.or(older.model),
            effort: self.effort.or(older.effort),
            permission_mode: self.permission_mode.or(older.permission_mode),
        }
    }

    /// What one record says.
    fn said(app: AppKind, record: &Value) -> Self {
        let word = |value: &Value| value.as_str().map(str::to_owned);
        match app {
            AppKind::Claude if record["isSidechain"] != true => Self {
                model: word(&record["message"]["model"]).filter(|model| model != "<synthetic>"),
                effort: word(&record["effort"]),
                permission_mode: record["permissionMode"]
                    .as_str()
                    .map(|mode| claude_mode(mode).into()),
            },
            AppKind::Codex if record["type"] == "turn_context" => {
                let turn = &record["payload"];
                Self {
                    model: word(&turn["model"]),
                    effort: word(&turn["effort"]),
                    permission_mode: codex_mode(turn).map(str::to_owned),
                }
            }
            // Changed between two turns: newer than the turn before it.
            AppKind::Codex if record["payload"]["type"] == "thread_settings_applied" => {
                let now = &record["payload"]["thread_settings"];
                Self {
                    model: word(&now["model"]),
                    effort: word(&now["collaboration_mode"]["settings"]["reasoning_effort"]),
                    permission_mode: codex_mode(now).map(str::to_owned),
                }
            }
            _ => Self::default(),
        }
    }
}

/// A mode RMA has no word for becomes the nearest one that allows no more:
/// what the App would refuse or allow by itself, the person is asked about.
fn claude_mode(mode: &str) -> &'static str {
    match mode {
        "acceptEdits" => "accept_edits",
        "plan" => "plan",
        "auto" => "auto",
        "bypassPermissions" => "bypass_permissions",
        _ => "manual",
    }
}

/// The reverse of what the Codex driver sends, by the same rule. None where
/// the record says nothing of it.
fn codex_mode(turn: &Value) -> Option<&'static str> {
    let sandbox = turn["sandbox_policy"]["type"]
        .as_str()
        .or_else(|| profile_sandbox(&turn["permission_profile"]));
    let approval = &turn["approval_policy"];
    if approval.is_null() && sandbox.is_none() && turn["permission_profile"].is_null() {
        return None;
    }
    let reviewed = turn["approvals_reviewer"] == "auto_review";
    Some(match (sandbox, approval.as_str()) {
        (Some("read-only"), _) => "plan",
        (Some("danger-full-access"), Some("never")) => "bypass_permissions",
        (Some("workspace-write"), Some("on-request")) if reviewed => "auto",
        (
            Some("workspace-write" | "danger-full-access"),
            Some("never" | "on-request" | "on-failure"),
        ) => "accept_edits",
        _ => "manual",
    })
}

/// The sandbox a newer Codex describes as a profile.
fn profile_sandbox(profile: &Value) -> Option<&'static str> {
    match profile["type"].as_str()? {
        "disabled" => Some("danger-full-access"),
        "managed" => {
            let files = &profile["file_system"];
            if files["type"] == "unrestricted" {
                return Some("danger-full-access");
            }
            let writes = files["entries"]
                .as_array()?
                .iter()
                .any(|entry| entry["access"] == "write");
            Some(if writes {
                "workspace-write"
            } else {
                "read-only"
            })
        }
        _ => None,
    }
}

/// The settings at the end of a log. Its newest records come first; the rest
/// is read once, from the front, only when they do not say.
fn read(app: AppKind, file: &mut LogFile, known: Option<Known>) -> std::io::Result<Known> {
    if let Some(known) = known {
        return scan(app, file, known, true);
    }
    let page = tail::latest(file, None, NEWEST, MAX_HISTORY_LINE)?;
    let found = page
        .records
        .iter()
        .rev()
        .filter_map(|record| record.value.as_ref())
        .fold(Settings::default(), |found, record| {
            found.or(Settings::said(app, record))
        });
    if found.model.is_some() && found.permission_mode.is_some() {
        return Ok(Known {
            next: page.next,
            found,
            ..Known::default()
        });
    }
    let older = scan(app, file, Known::default(), found.model.is_none())?;
    Ok(Known {
        found: found.or(older.found),
        ..older
    })
}

/// Reads on from where `known` ends. A log can be very large, so only the
/// lines that can say something are taken apart.
fn scan(
    app: AppKind,
    file: &mut LogFile,
    mut known: Known,
    model_too: bool,
) -> std::io::Result<Known> {
    let names: &[&str] = match app {
        AppKind::Claude if model_too => &["\"permissionMode\"", "\"model\""],
        AppKind::Claude => &["\"permissionMode\""],
        AppKind::Codex => &["\"turn_context\"", "\"thread_settings_applied\""],
    };
    file.seek(SeekFrom::Start(known.next))?;
    let mut reader = BufReader::with_capacity(256 * 1024, file);
    let from = known.next;
    known.next = tail::lines(&mut reader, from, MAX_HISTORY_LINE, |_, line| {
        let line = line.map(<[u8]>::trim_ascii);
        if line.is_some_and(<[u8]>::is_empty) {
            return true;
        }
        let whole = line
            .filter(|line| line.ends_with(b"}"))
            .and_then(|line| std::str::from_utf8(line).ok());
        let Some(line) = whole else {
            known.gaps = true;
            return true;
        };
        if names.iter().any(|name| line.contains(*name)) {
            match serde_json::from_str::<Value>(line) {
                Ok(record) => {
                    let older = std::mem::take(&mut known.found);
                    known.found = Settings::said(app, &record).or(older);
                }
                Err(_) => known.gaps = true,
            }
        }
        true
    })?;
    Ok(known)
}

impl NativeChats {
    /// What the chat last ran with. A setting that is missing is one its log
    /// never says; an error means that the log could not tell.
    pub fn settings(&self, id: &str) -> Result<Settings, ReadError> {
        let entry = self.entry_of(id)?;
        if entry.conflict {
            return Err(ReadError::Changed);
        }
        let mut file = self.open_log(&entry)?;
        let known = self.known_settings().get(id).cloned().filter(|known| {
            known.generation == entry.generation
                && tail::starts_at(&mut file, known.next).is_ok_and(|starts| starts)
        });
        let known = Known {
            generation: entry.generation.clone(),
            ..read(entry.app, &mut file, known).map_err(|_| ReadError::Unavailable)?
        };
        let found = known.found.clone();
        let unsure = known.gaps && found.permission_mode.is_none();
        self.known_settings().insert(id.to_owned(), known);
        if unsure {
            return Err(ReadError::Unavailable);
        }
        Ok(found)
    }

    /// The same, for the console. It waits for its turn: a chat that opens
    /// reads its history at the same time.
    pub async fn read_settings(self: &Arc<Self>, id: String) -> Result<Settings, ReadError> {
        let turn = Arc::clone(&self.reads).acquire_owned().await;
        let _turn = turn.map_err(|_| ReadError::Unavailable)?;
        let chats = Arc::clone(self);
        tokio::task::spawn_blocking(move || chats.settings(&id))
            .await
            .map_err(|_| ReadError::Unavailable)?
    }

    fn known_settings(
        &self,
    ) -> std::sync::MutexGuard<'_, std::collections::BTreeMap<String, Known>> {
        self.settings.lock().unwrap_or_else(|err| err.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;
    use std::io::Write;

    #[test]
    fn a_mode_rma_has_no_word_for_never_allows_more() {
        let claude = |mode: &str| {
            let record = json!({"type":"user","permissionMode":mode});
            Settings::said(AppKind::Claude, &record).permission_mode
        };
        assert_eq!(claude("acceptEdits").as_deref(), Some("accept_edits"));
        assert_eq!(
            claude("bypassPermissions").as_deref(),
            Some("bypass_permissions")
        );
        for unknown in ["default", "dontAsk", "something-new"] {
            assert_eq!(claude(unknown).as_deref(), Some("manual"), "{unknown}");
        }
        let codex = |approval: Value, sandbox: &str| {
            codex_mode(&json!({"approval_policy":approval,"sandbox_policy":{"type":sandbox}}))
        };
        for (approval, sandbox, mode) in [
            ("never", "danger-full-access", "bypass_permissions"),
            ("on-request", "danger-full-access", "accept_edits"),
            ("untrusted", "danger-full-access", "manual"),
            ("never", "workspace-write", "accept_edits"),
            ("on-request", "workspace-write", "accept_edits"),
            ("untrusted", "workspace-write", "manual"),
            ("never", "read-only", "plan"),
            ("untrusted", "read-only", "plan"),
            ("never", "something-new", "manual"),
        ] {
            assert_eq!(
                codex(approval.into(), sandbox),
                Some(mode),
                "{approval} {sandbox}"
            );
        }
        let granular = json!({"granular":{"rules":true}});
        assert_eq!(codex(granular, "danger-full-access"), Some("manual"));
        let auto = json!({"approval_policy":"on-request","approvals_reviewer":"auto_review",
            "sandbox_policy":{"type":"workspace-write"}});
        assert_eq!(codex_mode(&auto), Some("auto"));
        assert_eq!(codex_mode(&json!({"model":"gpt"})), None);
    }

    #[test]
    fn a_codex_change_between_turns_counts() {
        let entries = |access: &str| {
            json!({"type":"managed","file_system":{"type":"restricted",
            "entries":[{"path":"x","access":"read"},{"path":"y","access":access}]}})
        };
        for (profile, mode) in [
            (json!({"type":"disabled"}), "bypass_permissions"),
            (entries("write"), "accept_edits"),
            (entries("read"), "plan"),
            (json!({"type":"external"}), "manual"),
        ] {
            let record = json!({"type":"event_msg","payload":{"type":"thread_settings_applied",
                "thread_settings":{"model":"gpt","approval_policy":"never","permission_profile":profile,
                "collaboration_mode":{"settings":{"reasoning_effort":"high"}}}}});
            let said = Settings::said(AppKind::Codex, &record);
            assert_eq!(said.permission_mode.as_deref(), Some(mode), "{record}");
            assert_eq!(said.effort.as_deref(), Some("high"));
        }
    }

    fn log(records: &[Value]) -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("log.jsonl");
        let lines: String = records.iter().map(|record| format!("{record}\n")).collect();
        fs::write(&path, lines).unwrap();
        (dir, path)
    }

    fn read_log(path: &std::path::Path, known: Option<Known>) -> Known {
        let mut file = LogFile::Plain(fs::File::open(path).unwrap());
        read(AppKind::Claude, &mut file, known).unwrap()
    }

    #[test]
    fn a_setting_is_found_however_far_back_and_then_only_what_is_new_is_read() {
        let mut records = vec![
            json!({"type":"user","permissionMode":"bypassPermissions"}),
            json!({"type":"user","permissionMode":"plan"}),
        ];
        records.extend(
            (0..NEWEST + 50)
                .map(|_| json!({"type":"assistant","effort":"high","message":{"model":"opus"}})),
        );
        records.push(json!({"type":"assistant","message":{"model":"<synthetic>"}}));
        let (_dir, path) = log(&records);
        let known = read_log(&path, None);
        assert_eq!(known.found.permission_mode.as_deref(), Some("plan"));
        assert_eq!(known.found.model.as_deref(), Some("opus"));
        assert_eq!(known.found.effort.as_deref(), Some("high"));
        assert!(!known.gaps);

        // The start is not looked at again.
        let read_to = known.next;
        assert_eq!(read_to, fs::metadata(&path).unwrap().len());
        let mut file = fs::File::options().append(true).open(&path).unwrap();
        writeln!(
            file,
            "{}",
            json!({"type":"user","permissionMode":"default"})
        )
        .unwrap();
        let known = read_log(&path, Some(known));
        assert_eq!(known.found.permission_mode.as_deref(), Some("manual"));
        assert_eq!(known.found.model.as_deref(), Some("opus"));
        assert!(known.next > read_to);
    }

    #[test]
    fn a_record_that_cannot_be_read_is_not_no_record() {
        let (_dir, path) = log(&[json!({"type":"assistant","message":{"model":"opus"}})]);
        assert!(!read_log(&path, None).gaps);
        let mut file = fs::File::options().append(true).open(&path).unwrap();
        file.write_all(b"{\"type\":\"user\",\"permissionMo\0\0\0\n")
            .unwrap();
        let known = read_log(&path, None);
        assert!(known.gaps && known.found.permission_mode.is_none());
    }
}

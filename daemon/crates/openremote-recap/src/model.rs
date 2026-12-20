use serde::{Deserialize, Serialize};

const WINDOW_SECS: i64 = 12 * 7 * 86400;
const MAX_RECORDS: usize = 10_000;
pub const SCHEMA_VERSION: u32 = 1;
pub const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Turn {
    pub app: String,
    pub project: String,
    pub start: i64,
    pub end: i64,
    pub files_changed: u32,
    pub lines_added: u32,
    pub lines_removed: u32,
    pub commands_run: u32,
    pub questions: u32,
}

#[derive(Clone, Copy, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Answer {
    #[default]
    Allow,
    Deny,
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Decision {
    pub app: String,
    pub date: i64,
    pub(crate) decision: Answer,
}

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct Prefs {
    pub enabled: bool,
    pub hide_projects: bool,
    pub last_shown_week: String,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            enabled: true,
            hide_projects: false,
            last_shown_week: String::new(),
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(default)]
pub struct History {
    pub schema_version: u32,
    pub turns: Vec<Turn>,
    pub decisions: Vec<Decision>,
    pub prefs: Prefs,
}

impl Default for History {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            turns: Vec::new(),
            decisions: Vec::new(),
            prefs: Prefs::default(),
        }
    }
}

#[derive(Serialize)]
pub struct HistoryView {
    turns: Vec<Turn>,
    decisions: Vec<Decision>,
    prefs: Prefs,
}

impl History {
    pub fn view(&self, since: i64) -> HistoryView {
        HistoryView {
            turns: self
                .turns
                .iter()
                .filter(|t| t.start >= since)
                .cloned()
                .collect(),
            decisions: self
                .decisions
                .iter()
                .filter(|d| d.date >= since)
                .cloned()
                .collect(),
            prefs: self.prefs.clone(),
        }
    }

    pub fn prune(&mut self, now: i64) -> bool {
        fn trim<T>(records: &mut Vec<T>, cutoff: i64, time: impl Fn(&T) -> i64) -> bool {
            let len = records.len();
            records.retain(|record| time(record) >= cutoff);
            let excess = records.len().saturating_sub(MAX_RECORDS);
            if excess != 0 {
                records.sort_by_key(time);
                records.drain(..excess);
            }
            records.len() != len
        }
        let cutoff = now.saturating_sub(WINDOW_SECS);
        trim(&mut self.turns, cutoff, |t| t.start) | trim(&mut self.decisions, cutoff, |d| d.date)
    }

    /// Apply the same name policy to a restored or older history as to new turns.
    pub fn clean_names(&mut self) -> bool {
        fn replace(name: &mut String, cleaned: String) -> bool {
            if *name == cleaned {
                return false;
            }
            *name = cleaned;
            true
        }
        let mut dirty = false;
        for turn in &mut self.turns {
            let (app, project) = (clean(&turn.app), basename(&turn.project));
            dirty |= replace(&mut turn.app, app) | replace(&mut turn.project, project);
        }
        for decision in &mut self.decisions {
            let app = clean(&decision.app);
            dirty |= replace(&mut decision.app, app);
        }
        dirty
    }
}

pub(crate) fn clean(name: &str) -> String {
    name.chars().filter(|c| !c.is_control()).take(64).collect()
}

fn basename(path: &str) -> String {
    clean(
        path.trim_end_matches(['/', '\\'])
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or_default(),
    )
}

#[derive(Clone)]
pub struct Origin {
    pub(crate) app: String,
    pub(crate) project: String,
}

impl Origin {
    pub fn new(app: &str, project_path: &str) -> Self {
        Self {
            app: clean(app),
            project: basename(project_path),
        }
    }
}

/// Shape of a local calendar date; the HTTP layer also validates the date.
pub fn is_week_key(week: &str) -> bool {
    week.len() == 10
        && week.bytes().enumerate().all(|(i, ch)| match i {
            4 | 7 => ch == b'-',
            _ => ch.is_ascii_digit(),
        })
}

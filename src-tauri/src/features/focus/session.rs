use std::path::Path;

use serde::{Deserialize, Serialize};

use super::engine::{Engine, Lengths, Phase};

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Preferences {
    pub(super) enabled: bool,
    pub(super) work_minutes: i64,
    pub(super) rest_minutes: i64,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            enabled: false,
            work_minutes: 25,
            rest_minutes: 5,
        }
    }
}

impl Preferences {
    pub(super) fn normalized(self) -> Self {
        Self {
            work_minutes: self.work_minutes.clamp(1, 60),
            rest_minutes: self.rest_minutes.clamp(1, 60),
            ..self
        }
    }

    fn lengths(self) -> Lengths {
        Lengths::new(
            self.work_minutes as u64 * 60_000,
            self.rest_minutes as u64 * 60_000,
        )
    }

    pub(super) fn load(path: Option<&Path>) -> Self {
        path.and_then(|path| std::fs::read(path).ok())
            .and_then(|raw| serde_json::from_slice::<Self>(&raw).ok())
            .unwrap_or_default()
            .normalized()
    }

    pub(super) fn save(self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let temp = path.with_extension(format!("{}.tmp", std::process::id()));
        let result = std::fs::write(&temp, serde_json::to_vec_pretty(&self)?)
            .and_then(|()| std::fs::rename(&temp, path));
        if result.is_err() {
            let _ = std::fs::remove_file(temp);
        }
        result
    }
}

#[derive(Clone, Copy)]
pub(super) enum Action {
    Observe,
    Start,
    Pause,
    Resume,
    Stop,
    Set(Preferences),
}

#[derive(Clone, Copy)]
struct Notice {
    phase: Phase,
    until: u64,
    id: u64,
}

pub(super) struct Session {
    pub(super) prefs: Preferences,
    engine: Engine,
    notice: Option<Notice>,
    pub(super) revision: u64,
}

/// IPC deadlines are Unix milliseconds (`Date.now()`); `remaining` is seconds.
/// A notice id identifies an entry into a phase, even if the phase name is
/// the same after sleep. Preference changes and pause/resume don't repeat it.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    #[serde(flatten)]
    prefs: Preferences,
    phase: Option<&'static str>,
    paused: bool,
    deadline: Option<u64>,
    remaining: f64,
    notice: Option<&'static str>,
    notice_until: Option<u64>,
    notice_id: Option<u64>,
    pub(super) revision: u64,
}

fn phase_name(phase: Phase) -> &'static str {
    match phase {
        Phase::Work => "work",
        Phase::Rest => "rest",
    }
}

impl Session {
    pub(super) fn new(prefs: Preferences) -> Self {
        Self {
            prefs,
            engine: Engine::default(),
            notice: None,
            revision: 0,
        }
    }

    pub(super) fn apply(&mut self, action: Action, now: u64) {
        let before = (self.prefs, self.engine);
        let lengths = self.prefs.lengths();
        // Start, Stop and turning off supersede an overdue phase rather than
        // announcing a phase the user asked to replace. Other actions settle
        // elapsed time before applying the action or changing future lengths.
        let mut entered = match action {
            Action::Start | Action::Stop | Action::Set(Preferences { enabled: false, .. }) => None,
            _ => self.engine.tick(now, lengths),
        };
        match action {
            Action::Observe => {}
            Action::Start if self.prefs.enabled => {
                self.engine.start(now, lengths);
                entered = Some(Phase::Work);
            }
            Action::Start => {}
            Action::Pause => self.engine.pause(now),
            Action::Resume => self.engine.resume(now),
            Action::Stop => self.engine.stop(),
            Action::Set(prefs) => {
                self.prefs = prefs;
                if !prefs.enabled {
                    self.engine.stop();
                }
            }
        }
        if before != (self.prefs, self.engine) || entered.is_some() {
            self.revision += 1;
        }
        if self.engine.phase().is_none() {
            self.notice = None;
        } else if let Some(phase) = entered {
            self.notice = Some(Notice {
                phase,
                until: now + 8_000,
                id: self.revision,
            });
        }
    }

    pub(super) fn wake_at(&self) -> Option<u64> {
        self.engine.deadline().map(|deadline| deadline + 50)
    }

    pub(super) fn snapshot(&self, now: u64) -> Snapshot {
        let notice = self.notice.filter(|notice| now < notice.until);
        Snapshot {
            prefs: self.prefs,
            phase: self.engine.phase().map(phase_name),
            paused: self.engine.paused(),
            deadline: self.engine.deadline(),
            remaining: self.engine.remaining(now) as f64 / 1_000.0,
            notice: notice.map(|notice| phase_name(notice.phase)),
            notice_until: notice.map(|notice| notice.until),
            notice_id: notice.map(|notice| notice.id),
            revision: self.revision,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ON: Preferences = Preferences {
        enabled: true,
        work_minutes: 25,
        rest_minutes: 5,
    };

    #[test]
    fn preferences_clamp_and_only_preferences_survive_relaunch() {
        let dir = std::env::temp_dir().join(format!("rma-focus-prefs-test-{}", std::process::id()));
        let path = dir.join("focus.json");
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(Preferences::load(Some(&path)), Preferences::default());
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            &path,
            br#"{"enabled":true,"workMinutes":-8,"restMinutes":120}"#,
        )
        .unwrap();
        let prefs = Preferences::load(Some(&path));
        let mut session = Session::new(prefs);
        session.apply(Action::Start, 1_000);
        assert_eq!(session.snapshot(1_000).deadline, Some(61_000));
        prefs.save(&path).unwrap();
        // Replacing an existing file must work as well as creating it.
        let off = Preferences {
            enabled: false,
            ..prefs
        };
        off.save(&path).unwrap();
        let reloaded = Session::new(Preferences::load(Some(&path))).snapshot(2_000);
        std::fs::remove_dir_all(dir).unwrap();
        assert_eq!(reloaded.prefs, off);
        assert_eq!(reloaded.prefs.work_minutes, 1);
        assert_eq!(reloaded.prefs.rest_minutes, 60);
        assert_eq!(reloaded.phase, None);
        assert_eq!(reloaded.deadline, None);
    }

    #[test]
    fn observe_after_sleep_returns_one_notice_even_when_landing_in_work_again() {
        let mut session = Session::new(ON);
        session.apply(Action::Start, 100);
        assert_eq!(session.wake_at(), Some(1_500_150));
        session.apply(Action::Observe, 3_600_600);
        let landed = session.snapshot(3_600_600);
        assert_eq!(landed.phase, Some("work"));
        assert_eq!(landed.deadline, Some(5_100_100));
        assert_eq!(landed.notice, Some("work"));
        assert_eq!(landed.notice_until, Some(3_608_600));
        assert_eq!(landed.notice_id, Some(landed.revision));
        session.apply(Action::Observe, 3_601_000);
        assert_eq!(session.snapshot(3_601_000).revision, landed.revision);
        assert_eq!(session.snapshot(3_608_600).notice, None);
    }

    #[test]
    fn pausing_after_deadline_freezes_the_landing_phase_without_a_sleep() {
        let mut session = Session::new(ON);
        session.apply(Action::Start, 100);
        session.apply(Action::Pause, 1_501_100);
        let paused = session.snapshot(2_000_000);
        assert_eq!(paused.phase, Some("rest"));
        assert!(paused.paused);
        assert_eq!(paused.remaining, 299.0);
        assert_eq!(session.wake_at(), None);
        session.apply(Action::Resume, 2_000_000);
        assert_eq!(session.wake_at(), Some(2_299_050));
    }

    #[test]
    fn changing_lengths_after_a_missed_deadline_does_not_rewrite_the_elapsed_schedule() {
        let mut session = Session::new(ON);
        session.apply(Action::Start, 100);
        session.apply(
            Action::Set(Preferences {
                work_minutes: 10,
                rest_minutes: 3,
                ..ON
            }),
            1_501_100,
        );
        assert_eq!(session.wake_at(), Some(1_800_150));
        session.apply(Action::Observe, 1_800_150);
        assert_eq!(session.wake_at(), Some(2_400_150));
    }

    #[test]
    fn disabling_abandons_the_session_and_never_restarts_it() {
        let mut session = Session::new(Preferences::default());
        session.apply(Action::Start, 0);
        assert_eq!(session.wake_at(), None);
        session.apply(Action::Set(ON), 1_000);
        session.apply(Action::Start, 1_000);
        session.apply(
            Action::Set(Preferences {
                enabled: false,
                ..ON
            }),
            2_000,
        );
        assert_eq!(session.wake_at(), None);
        let disabled = session.snapshot(2_000);
        assert_eq!(disabled.phase, None);
        assert_eq!(disabled.notice, None);
        session.apply(Action::Observe, 2_000_000);
        session.apply(Action::Set(ON), 2_000_000);
        session.apply(Action::Resume, 2_000_000);
        assert_eq!(session.snapshot(2_000_000).phase, None);
    }

    #[test]
    fn explicit_stop_clears_the_notice_and_wake_without_changing_preferences() {
        let mut session = Session::new(ON);
        session.apply(Action::Start, 10_000);
        session.apply(Action::Stop, 10_050);
        assert_eq!(session.wake_at(), None);
        let idle = session.snapshot(10_050);
        assert_eq!(idle.notice, None);
        assert_eq!(idle.prefs, ON);
    }

    #[test]
    fn snapshot_serializes_wall_clock_deadlines_and_notice_identity() {
        let mut session = Session::new(ON);
        session.apply(Action::Start, 1_000);
        session.apply(Action::Pause, 1_250);
        let json = serde_json::to_value(session.snapshot(1_250)).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "enabled": true, "workMinutes": 25, "restMinutes": 5,
                "phase": "work", "paused": true, "deadline": null, "remaining": 1499.75,
                "notice": "work", "noticeUntil": 9000, "noticeId": 1, "revision": 2,
            })
        );
    }
}

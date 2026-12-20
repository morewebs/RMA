//! Deadline arithmetic, with all times in milliseconds and `now` supplied by the caller.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Phase {
    Work,
    Rest,
}

impl Phase {
    fn other(self) -> Self {
        match self {
            Self::Work => Self::Rest,
            Self::Rest => Self::Work,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Lengths {
    work: u64,
    rest: u64,
}

impl Lengths {
    pub(super) fn new(work: u64, rest: u64) -> Self {
        Self {
            work: work.max(1_000),
            rest: rest.max(1_000),
        }
    }

    fn for_phase(self, phase: Phase) -> u64 {
        match phase {
            Phase::Work => self.work,
            Phase::Rest => self.rest,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Engine {
    #[default]
    Idle,
    Running {
        phase: Phase,
        deadline: u64,
    },
    Paused {
        phase: Phase,
        remaining: u64,
    },
}

impl Engine {
    pub(super) fn phase(self) -> Option<Phase> {
        match self {
            Self::Idle => None,
            Self::Running { phase, .. } | Self::Paused { phase, .. } => Some(phase),
        }
    }

    pub(super) fn paused(self) -> bool {
        matches!(self, Self::Paused { .. })
    }

    pub(super) fn deadline(self) -> Option<u64> {
        match self {
            Self::Running { deadline, .. } => Some(deadline),
            _ => None,
        }
    }

    pub(super) fn remaining(self, now: u64) -> u64 {
        match self {
            Self::Running { deadline, .. } => deadline.saturating_sub(now),
            Self::Paused { remaining, .. } => remaining,
            Self::Idle => 0,
        }
    }

    pub(super) fn start(&mut self, now: u64, lengths: Lengths) {
        *self = Self::Running {
            phase: Phase::Work,
            deadline: now + lengths.work,
        };
    }

    // The caller settles any elapsed phases before pausing.
    pub(super) fn pause(&mut self, now: u64) {
        if let Self::Running { phase, .. } = *self {
            *self = Self::Paused {
                phase,
                remaining: self.remaining(now),
            };
        }
    }

    pub(super) fn resume(&mut self, now: u64) {
        if let Self::Paused { phase, remaining } = *self {
            *self = Self::Running {
                phase,
                deadline: now + remaining,
            };
        }
    }

    pub(super) fn stop(&mut self) {
        *self = Self::Idle;
    }

    pub(super) fn tick(&mut self, now: u64, lengths: Lengths) -> Option<Phase> {
        let Self::Running { phase, deadline } = *self else {
            return None;
        };
        if now < deadline {
            return None;
        }
        let (phase, deadline) = Self::land(phase.other(), deadline, now, lengths);
        *self = Self::Running { phase, deadline };
        Some(phase)
    }

    fn land(first: Phase, boundary: u64, now: u64, lengths: Lengths) -> (Phase, u64) {
        // Skip whole cycles, including after a long sleep. The leftover time
        // belongs to exactly one phase of the original schedule.
        let offset = (now - boundary) % (lengths.work + lengths.rest);
        let cycle_start = now - offset;
        let first_end = lengths.for_phase(first);
        if offset < first_end {
            (first, cycle_start + first_end)
        } else {
            let second = first.other();
            (second, cycle_start + first_end + lengths.for_phase(second))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths_shorter_than_one_second_are_raised() {
        let lengths = Lengths::new(0, 999);
        let mut engine = Engine::default();
        engine.start(100, lengths);
        assert_eq!(engine.deadline(), Some(1_100));
        assert_eq!(engine.tick(1_100, lengths), Some(Phase::Rest));
        assert_eq!(engine.deadline(), Some(2_100));
    }

    #[test]
    fn starting_again_resets_to_a_full_work_phase() {
        let lengths = Lengths::new(25_000, 5_000);
        let mut engine = Engine::default();
        engine.start(100, lengths);
        engine.tick(26_000, lengths);
        engine.pause(27_000);
        engine.start(40_000, lengths);
        assert_eq!(engine.phase(), Some(Phase::Work));
        assert_eq!(engine.remaining(40_000), 25_000);
        assert_eq!(engine.deadline(), Some(65_000));
    }

    #[test]
    fn pause_freezes_remaining_and_resume_uses_it() {
        let lengths = Lengths::new(25_000, 5_000);
        let mut engine = Engine::default();
        engine.start(100, lengths);
        engine.pause(1_350);
        assert_eq!(engine.deadline(), None);
        assert!(engine.paused());
        assert_eq!(engine.tick(150_000, lengths), None);
        assert_eq!(engine.remaining(150_000), 23_750);
        engine.resume(150_000);
        assert_eq!(engine.deadline(), Some(173_750));
        assert_eq!(engine.phase(), Some(Phase::Work));
        assert!(!engine.paused());
    }

    #[test]
    fn a_late_tick_does_not_shift_the_schedule() {
        let lengths = Lengths::new(25_000, 5_000);
        let mut engine = Engine::default();
        engine.start(100, lengths);
        assert_eq!(engine.tick(25_099, lengths), None);
        assert_eq!(engine.tick(26_000, lengths), Some(Phase::Rest));
        assert_eq!(engine.deadline(), Some(30_100));
        assert_eq!(engine.tick(30_100, lengths), Some(Phase::Work));
        assert_eq!(engine.deadline(), Some(55_100));
    }

    #[test]
    fn sleep_reports_only_the_landing_phase_even_if_its_name_is_unchanged() {
        let lengths = Lengths::new(25_000, 5_000);
        for (now, phase, end) in [(63_000, Phase::Work, 85_100), (87_000, Phase::Rest, 90_100)] {
            let mut engine = Engine::default();
            engine.start(100, lengths);
            assert_eq!(engine.tick(now, lengths), Some(phase));
            assert_eq!(engine.deadline(), Some(end));
            assert_eq!(engine.tick(now, lengths), None, "nothing to replay");
        }
    }

    #[test]
    fn new_lengths_only_take_effect_at_the_following_boundary() {
        let mut engine = Engine::default();
        engine.start(0, Lengths::new(25_000, 5_000));
        let new = Lengths::new(10_000, 3_000);
        assert_eq!(engine.tick(20_000, new), None);
        assert_eq!(engine.deadline(), Some(25_000));
        assert_eq!(engine.tick(25_000, new), Some(Phase::Rest));
        assert_eq!(engine.deadline(), Some(28_000));
        assert_eq!(engine.tick(28_000, new), Some(Phase::Work));
        assert_eq!(engine.deadline(), Some(38_000));
    }

    #[test]
    fn stop_discards_a_paused_session() {
        let mut engine = Engine::default();
        engine.start(0, Lengths::new(25_000, 5_000));
        engine.pause(1_000);
        engine.stop();
        engine.resume(10_000);
        assert_eq!(engine.phase(), None);
        assert_eq!(engine.deadline(), None);
        assert_eq!(engine.remaining(10_000), 0);
    }
}

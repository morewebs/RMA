//! What each agent has seen, and one lock per real file.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};
use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard};

pub(crate) type Hash = [u8; 32];

/// How long shown project rules count as known to an agent.
const RULES_LAST: Duration = Duration::from_secs(30 * 60);
const MOST_READS: usize = 8_192;
const MOST_RULES: usize = 4_096;

#[derive(Default)]
pub(super) struct State {
    reads: Mutex<HashMap<(String, PathBuf), (Hash, Instant)>>,
    rules: Mutex<HashMap<(String, PathBuf), Instant>>,
    locks: Mutex<HashMap<PathBuf, Weak<AsyncMutex<()>>>>,
}

pub(super) enum Seen {
    Never,
    Changed,
    Current,
}

pub(crate) fn hash(bytes: &[u8]) -> Hash {
    Sha256::digest(bytes).into()
}

fn held<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Makes room by dropping the oldest quarter.
fn bound<V>(map: &mut HashMap<(String, PathBuf), V>, most: usize, at: impl Fn(&V) -> Instant) {
    if map.len() <= most {
        return;
    }
    let mut times: Vec<Instant> = map.values().map(&at).collect();
    times.sort_unstable();
    let oldest = times[times.len() / 4];
    map.retain(|_, value| at(value) > oldest);
}

impl State {
    pub fn saw(&self, agent: &str, key: &Path, hash: Hash) {
        let mut reads = held(&self.reads);
        reads.insert(
            (agent.to_string(), key.to_path_buf()),
            (hash, Instant::now()),
        );
        bound(&mut reads, MOST_READS, |(_, at)| *at);
    }

    pub fn seen(&self, agent: &str, key: &Path, now: &Hash) -> Seen {
        match held(&self.reads).get(&(agent.to_string(), key.to_path_buf())) {
            None => Seen::Never,
            Some((hash, _)) if hash == now => Seen::Current,
            Some(_) => Seen::Changed,
        }
    }

    /// Waits for the file's lock. Every agent and undo takes the same one.
    pub async fn lock(&self, key: &Path) -> OwnedMutexGuard<()> {
        let lock = {
            let mut locks = held(&self.locks);
            if locks.len() >= 256 {
                locks.retain(|_, lock| lock.strong_count() > 0);
            }
            let known = locks.get(key).and_then(Weak::upgrade);
            known.unwrap_or_else(|| {
                let lock = Arc::new(AsyncMutex::new(()));
                locks.insert(key.to_path_buf(), Arc::downgrade(&lock));
                lock
            })
        };
        lock.lock_owned().await
    }

    /// Whether the agent has not been shown this rule file lately. Counts it
    /// as shown from now on.
    pub fn claim_rules(&self, agent: &str, key: &Path) -> bool {
        self.claim_rules_at(agent, key, Instant::now())
    }

    fn claim_rules_at(&self, agent: &str, key: &Path, now: Instant) -> bool {
        let mut rules = held(&self.rules);
        let id = (agent.to_string(), key.to_path_buf());
        let known = rules
            .get(&id)
            .is_some_and(|at| now.saturating_duration_since(*at) < RULES_LAST);
        if !known {
            rules.insert(id, now);
            bound(&mut rules, MOST_RULES, |at| *at);
        }
        !known
    }

    /// Counts a rule file as shown just now.
    pub fn showed_rules(&self, agent: &str, key: &Path) {
        let mut rules = held(&self.rules);
        rules.insert((agent.to_string(), key.to_path_buf()), Instant::now());
        bound(&mut rules, MOST_RULES, |at| *at);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_come_back_after_half_an_hour() {
        let state = State::default();
        let (file, start) = (Path::new("/p/AGENTS.md"), Instant::now());
        assert!(state.claim_rules_at("a", file, start));
        assert!(!state.claim_rules_at("a", file, start + Duration::from_secs(29 * 60)));
        assert!(state.claim_rules_at("b", file, start));
        assert!(state.claim_rules_at("a", file, start + Duration::from_secs(31 * 60)));
    }

    #[tokio::test]
    async fn memory_stays_bounded() {
        let state = State::default();
        for n in 0..(MOST_READS + 500) {
            let key = PathBuf::from(format!("/f/{n}"));
            state.saw("a", &key, [0; 32]);
            state.showed_rules("a", &key);
            drop(state.lock(&key).await);
        }
        assert!(held(&state.reads).len() <= MOST_READS);
        assert!(held(&state.rules).len() <= MOST_RULES);
        assert!(held(&state.locks).len() <= 256);
        let last = PathBuf::from(format!("/f/{}", MOST_READS + 499));
        assert!(matches!(state.seen("a", &last, &[0; 32]), Seen::Current));
    }
}

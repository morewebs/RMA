// How long the person has worked with agents without a break, so the companion
// grows sleepy after a long stretch. Timestamps in memory only: no timer, and
// nothing is saved.
//
// The work streak is adapted from MIT-licensed code, see THIRD-PARTY_NOTICES.md.

export const BREAK_MS = 20 * 60 * 1000
export const SLEEPY_MS = 2 * 3600 * 1000
export const VERY_SLEEPY_MS = 3 * 3600 * 1000

export function createStreak() {
  let start = null
  let last = null
  // A break is 20 minutes without agent work, or away from keyboard and mouse.
  const going = (now, userIdleMs) => start != null && now - last < BREAK_MS && userIdleMs < BREAK_MS
  return {
    activity(now, userIdleMs = 0) {
      if (!going(now, userIdleMs)) start = now
      last = now
    },
    tiredness(now, userIdleMs = 0) {
      if (!going(now, userIdleMs)) {
        start = null
        last = null
        return 0
      }
      const worked = now - start
      if (worked >= VERY_SLEEPY_MS) return 1
      return worked >= SLEEPY_MS ? 0.7 : 0
    },
  }
}

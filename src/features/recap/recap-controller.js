// When the Monday card opens. Adapted from Coucou's recap controller (MIT, see
// THIRD-PARTY_NOTICES.md): once a week, from Monday 8:00, at a moment the
// person is already there, and never on a timer. The clock, the delay and what
// counts as busy are handed in.

import { dayKey, mondayOf, previousWeekStart, shouldAutoShow, summarize } from '../../recap-summary.js'
import { canonical } from '../../status-words.js'

// Long enough not to land on top of what brought the person here.
export const SHOW_DELAY_MS = 1500

export function createRecapController({ client, now = () => new Date(), isQuiet, show }) {
  let checking = false

  async function lastWeek(at) {
    const start = previousWeekStart(at)
    const history = await client.history(start.getTime() / 1000)
    return { prefs: history.prefs, summary: summarize(history, start), weekStart: start }
  }

  return {
    /** Shows the card if this is the moment. Resolves true when it did. */
    async check() {
      const at = now()
      // The clock first: six days out of seven this is all that runs.
      if (checking || !shouldAutoShow(at, '') || !isQuiet()) return false
      checking = true
      try {
        const week = dayKey(mondayOf(at))
        const loaded = await lastWeek(at)
        if (!loaded.prefs.enabled || !shouldAutoShow(at, loaded.prefs.last_shown_week) || !loaded.summary) return false
        await new Promise((resolve) => setTimeout(resolve, SHOW_DELAY_MS))
        if (!isQuiet()) return false
        // Marked before it is shown, so two windows never both show it.
        if ((await client.markShown(week))?.marked !== true) return false
        show({ ...loaded, week })
        return true
      } catch {
        // Nothing was asked for, so nothing is said; the next moment tries again.
        return false
      } finally {
        checking = false
      }
    },

    /** Asked for by the person: any day, an empty week included. */
    async open() {
      const at = now()
      show({ ...await lastWeek(at), week: dayKey(mondayOf(at)), asked: true })
    },
  }
}

const busy = (status) => ['starting', 'working'].includes(canonical(status))

/** Whether a chat went to work since the last look. `seen` is kept by the caller. */
export function startedWork(seen, sessions) {
  // Not the size: a window can open with no chats at all.
  const first = !seen.looked
  seen.looked = true
  let started = false
  for (const { id, status } of sessions ?? []) {
    const working = busy(status)
    if (!first && working && !seen.get(id)) started = true
    seen.set(id, working)
  }
  return started
}

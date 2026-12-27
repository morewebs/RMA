// A plan limit that is nearly used up, told once. Pure; use-low-limits.js
// feeds it what each computer reads of its Apps' limits.

import { troubleNote, usageView } from '../../app-usage.js'
import { limitWhen } from '../../chat-limit.js'
import { harnessName } from '../../harness-names.js'

export const LOW = 10
// A limit that comes back this far may run low, and be told, again.
const CLEAR = 20

const PERIODS = { daily: 'daily limit', weekly: 'weekly limit', monthly: 'monthly limit' }

function limitWords({ period, group }) {
  const hours = /^(\d+)h$/.exec(period ?? '')?.[1]
  const name = hours ? `${hours}-hour limit` : PERIODS[period] ?? 'limit'
  return group ? `${name} for ${group}` : name
}

export function createLowTracker() {
  const seen = new Map()

  /** `rows` as `/app-usage` gives them. The first look at a limit is never news. */
  function observe(device, rows, now = Date.now()) {
    const events = []
    for (const account of usageView(rows, null, now).accounts) {
      // Numbers from before a failed check are not news.
      if (troubleNote(account, now)) continue
      for (const limit of account.windows) {
        const id = [device, account.app, account.id ?? '', limit.period ?? limit.label, limit.group ?? ''].join(':')
        const before = seen.get(id)
        const low = limit.left < LOW
        const told = Boolean(before?.told && limit.left < CLEAR) || low
        seen.set(id, { told })
        // A used-up limit tells through the chat it stops.
        if (!before || before.told || !low || limit.left <= 0) continue
        events.push({
          key: `low:${id}:${limit.reset ?? ''}`,
          harness: account.app,
          title: `${harnessName(account.app)}: ${limit.left}% left`,
          line: `The ${limitWords(limit)} is nearly used up.${limit.reset ? ` It resets ${limitWhen(limit.reset, now)}.` : ''}`,
        })
      }
    }
    return events
  }

  return { observe }
}

/** This computer, among the names of others. */
export const HERE = 'here'

/** The computers with a chat at work, joined by commas, or null. Limits only run down there. */
export const devicesAtWork = (sessions, rows, thisDevice) => {
  const working = new Set(rows.filter((row) => row.status === 'working' && !row.offline).map((row) => row.id))
  const devices = (sessions ?? []).filter((session) => working.has(session.id))
    .map((session) => (session.executor && session.executor !== thisDevice ? session.executor : HERE))
  return [...new Set(devices)].sort().join(',') || null
}

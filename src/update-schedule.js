// When RMA looks for a newer release, and when it may say so. Nothing is
// asked of the network until the person says yes, or presses Check now.
// Pure: updates.js runs the clock and draws nothing either.

const HOUR = 3600 * 1000

// The first tick waits for the app to come up. After that one a hour, a look
// at most every six, and a day between two askings or two announcements.
export const FIRST_TICK = 30_000
export const TICK = HOUR
export const CHECK_INTERVAL = 6 * HOUR
export const SNOOZE = 24 * HOUR
export const ASK_AGAIN = 24 * HOUR

export const PREFS_KEY = 'openremote-update-prefs'
// The switch this replaces, which was on unless turned off.
export const OLD_SWITCH_KEY = 'openremote-check-updates'

/** A clock set back would otherwise put the last time in the future for good. */
export const due = (last, now, interval) => !Number.isFinite(last) || last <= 0 || now < last || now - last >= interval

const EMPTY = Object.freeze({ consent: null, lastCheck: 0, snoozedVersion: null, snoozedAt: 0, askedAt: 0 })

export const shouldAsk = (prefs, now) => prefs.consent == null && (!prefs.askedAt || now - prefs.askedAt > ASK_AGAIN || now < prefs.askedAt)

export const shouldAnnounce = (prefs, version, now) =>
  Boolean(version) && !(prefs.snoozedVersion === version && !due(prefs.snoozedAt, now, SNOOZE))

/** What one tick does: 'ask', 'check', 'announce' or null. */
export function tickAction(prefs, { launch, now }) {
  if (prefs.consent == null) return shouldAsk(prefs, now) ? 'ask' : null
  if (prefs.consent !== true) return null
  return launch || due(prefs.lastCheck, now, CHECK_INTERVAL) ? 'check' : 'announce'
}

/** The preferences, in this browser profile. A refused write is kept in memory. */
export function createUpdatePrefs(storage) {
  let memory = null
  function read() {
    if (memory) return memory
    try {
      const saved = JSON.parse(storage?.getItem(PREFS_KEY) ?? 'null')
      return { ...EMPTY, ...(saved && typeof saved === 'object' ? saved : null) }
    } catch {
      return { ...EMPTY }
    }
  }
  function write(change) {
    const next = { ...read(), ...change }
    try {
      storage.setItem(PREFS_KEY, JSON.stringify(next))
      memory = null
    } catch {
      memory = next
    }
    return next
  }
  // Once: a switch the person had set keeps their answer. One they never
  // touched leaves the question unasked, so it gets asked.
  function migrate() {
    try {
      const old = storage.getItem(OLD_SWITCH_KEY)
      if (old !== 'on' && old !== 'off') return
      if (read().consent == null) write({ consent: old === 'on' })
      storage.removeItem(OLD_SWITCH_KEY)
    } catch {
      /* storage unavailable: nothing to carry over */
    }
  }
  return { read, write, migrate }
}

/**
 * One line about a release, from its notes: the bold part of the first bullet
 * under the first heading starting "What" or "New", else the bullet's words.
 */
export function headline(notes) {
  const lines = String(notes ?? '').split('\n')
  const start = lines.findIndex((line) => /^##\s+(what|new)/i.test(line.trim()))
  if (start < 0) return null
  for (const raw of lines.slice(start + 1)) {
    const line = raw.trim()
    if (line.startsWith('## ')) break
    const bullet = /^[-*+]\s+(.*)$/.exec(line)?.[1]
    if (!bullet) continue
    const bold = /\*\*(.+?)\*\*/.exec(bullet)?.[1]
    if (bold) return bold.trim()
    const words = [...bullet.replaceAll('*', '').trim()]
    if (!words.length) return null
    return words.length > 70 ? `${words.slice(0, 68).join('').trimEnd()}…` : words.join('')
  }
  return null
}

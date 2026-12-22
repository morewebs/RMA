// Whether a waiting update tints the companion. Pure.

export const LATER_MS = 24 * 3600 * 1000

/** `later` is the person's last "Later": { version, at }. A stamp in the future does not count. */
export function updateWaiting({ allowed, latest, busy = false, failed = false, later = null, now = Date.now() }) {
  if (!allowed || !latest || busy || failed) return false
  if (later && later.version === latest) {
    const since = now - later.at
    if (since >= 0 && since < LATER_MS) return false
  }
  return true
}

/** Only over an idle or sleeping companion, with nothing to approve and no quiet. */
export function showsUpdateHint({ state, approvalPending = false, quiet = false, ...waiting }) {
  return updateWaiting(waiting) && !approvalPending && !quiet && (state === 'idle' || state === 'asleep')
}

/** The inputs as the console's updater holds them (updates.js). Only a person who said yes to looking is told. */
export function updateInputs(update) {
  return {
    allowed: update.consent === true && update.enabled !== false,
    latest: update.available ? String(update.available.version ?? update.available) : null,
    busy: Boolean(update.checking || update.installing),
    failed: Boolean(update.error),
    later: update.later ?? null,
  }
}

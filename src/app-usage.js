export function accountUsage(accounts, app, id = null) {
  return accounts.find(row => row.app === app && (row.id ?? null) === id)
}

export function usageView(rows, chat, now = Date.now()) {
  const active = accountUsage(rows, chat?.harness, chat?.appAccountId)
  const accounts = rows.map(row => {
    const windows = row.windows
      .filter(w => Number.isFinite(w.left) && (w.reset == null || w.reset > now))
      .map(w => w.label === 'Weekly' ? { ...w, label: 'Weekly limit' } : w)
    const weeklyMissing = ['codex', 'claude', 'agy'].includes(row.app) &&
      !windows.some(w => w.label === 'Weekly limit')
    return { ...row, active: row === active, windows, weeklyMissing }
  }).sort((a, b) => Number(b.active) - Number(a.active))
  const selected = accounts.find(account => account.active)
  const remaining = label => selected?.windows.find(w => w.label === label)?.left ?? null
  return { accounts, ring: { fiveHour: remaining('5-hour limit'), weekly: remaining('Weekly limit') } }
}

const MINUTE = 60_000

/** How long ago the limits were read, or null when nobody said. */
export function checkedWords(at, now = Date.now()) {
  if (!Number.isFinite(at)) return null
  const ago = Math.max(0, now - at)
  if (ago < MINUTE) return 'just now'
  if (ago < 60 * MINUTE) return `${Math.floor(ago / MINUTE)} min ago`
  if (ago < 48 * 60 * MINUTE) return `${Math.floor(ago / (60 * MINUTE))} h ago`
  return `${Math.floor(ago / (24 * 60 * MINUTE))} days ago`
}

const TROUBLE = {
  offline: 'Couldn’t connect.',
  unreached: 'Couldn’t reach the computer that runs this App.',
  stale: 'Couldn’t check the limits.',
  rate_limited: 'The provider is limiting checks for now.',
}

/** Why the limits are not fresh, and how old they are. Null when they are fresh. */
export function usageTrouble(account, now = Date.now()) {
  const why = TROUBLE[account?.status]
  if (!why) return null
  const checked = checkedWords(account.checked_at, now)
  return checked ? `${why} These are from ${checked === 'just now' ? 'a moment ago' : checked}.` : `${why} RMA will try again.`
}

/** What a check that never came back leaves: the limits there were, said to be old. */
export function unreachedRows(rows) {
  return Array.isArray(rows) && rows.length ? rows.map((row) => ({ ...row, status: 'unreached' })) : false
}

/** How long until the next check. An outage is asked about more often, so it is soon over here too. */
export function usageDelay(rows, open) {
  const cut = !rows || rows.some((row) => row.status === 'offline' || row.status === 'unreached')
  return cut ? 20_000 : open ? MINUTE : 5 * MINUTE
}

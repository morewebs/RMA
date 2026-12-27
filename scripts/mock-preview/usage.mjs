// Sample App limits of every shape the App usage panel has to show. All made up.

const MINUTE = 60_000
const HOUR = 60 * MINUTE
const DAY = 24 * HOUR

/**
 * `usage` is two Antigravity accounts that report different things, and one
 * account of each other kind. `older` is the same from a daemon that sends
 * labels alone, `low` has limits that ran out or are about to, and `none` has
 * no accounts.
 */
export function usageAccounts(kind = 'usage', now = Date.now()) {
  if (kind === 'none') return []
  const limit = (label, period, left, wait = null, group = null) =>
    ({ label, group, period, left, reset: wait == null ? null : now + wait })
  const five = (left, wait) => limit('5-hour limit', '5h', left, wait)
  const week = (left, wait) => limit('Weekly', 'weekly', left, wait)
  const low = kind === 'low'
  const accounts = [
    { app: 'agy', id: null, label: null, plan: null, credits: null, windows: [
      limit('Gemini Models Weekly', 'weekly', 99, 11 * HOUR + MINUTE, 'Gemini Models'),
      limit('Gemini Models 5-hour limit', '5h', 100, 5 * HOUR, 'Gemini Models'),
      limit('Claude and GPT models Weekly', 'weekly', low ? 12 : 100, low ? 3 * DAY : null, 'Claude and GPT models'),
      limit('Claude and GPT models 5-hour limit', '5h', low ? 0 : 100, low ? 95 * MINUTE : null, 'Claude and GPT models'),
    ] },
    { app: 'agy', id: 'agy-2', label: '2', plan: null, credits: null, windows: [
      week(96, 6 * DAY + 16 * HOUR), five(100, 5 * HOUR),
    ] },
    { app: 'claude', id: null, label: null, plan: 'max', credits: null, windows: [
      five(low ? 4 : 63, 2 * HOUR + 10 * MINUTE), week(41, 3 * DAY + 4 * HOUR),
      limit('Weekly Opus', 'weekly', 72, 3 * DAY + 4 * HOUR, 'Opus'),
    ] },
    { app: 'claude', id: 'long', label: 'Northwind client production and support', plan: 'team', credits: null,
      status: 'stale', checked_at: now - 48 * MINUTE, windows: [five(18, 28 * MINUTE), week(55, 2 * DAY)] },
    { app: 'codex', id: null, label: null, plan: 'plus', credits: 35, windows: [five(92, HOUR), week(59, 3 * DAY)] },
    { app: 'grok', id: null, label: null, plan: 'supergrok', credits: null, windows: [week(76, 4 * DAY + 2 * HOUR)] },
    { app: 'muse', id: null, label: null, plan: 'Power', credits: null, windows: [five(58, 3 * HOUR), week(93, 5 * DAY)] },
  ].map((row) => ({ checked_at: now, ...row }))
  if (kind !== 'older') return accounts
  return accounts.map((row) => ({ ...row, windows: row.windows.map(({ label, left, reset }) => ({ label, left, reset })) }))
}

import { effectiveLeft, resetPassed } from './usage-plan.js'

export function accountUsage(accounts, app, id = null) {
  return accounts.find(row => row.app === app && (row.id ?? null) === id)
}

export function usageView(rows, chat, now = Date.now()) {
  const active = accountUsage(rows, chat?.harness, chat?.appAccountId)
  const accounts = rows.map(row => {
    const windows = row.windows
      .filter(w => Number.isFinite(w.left))
      .map(w => w.label === 'Weekly' ? { ...w, label: 'Weekly limit' } : w)
      // A window that has started over stays on screen as unused.
      .map(w => resetPassed(w, now) ? { ...w, left: effectiveLeft(w, now), resetReady: true } : w)
    const weeklyMissing = ['codex', 'claude'].includes(row.app) &&
      !windows.some(w => w.label === 'Weekly limit')
    return { ...row, active: row === active, windows, weeklyMissing }
  }).sort((a, b) => Number(b.active) - Number(a.active))
  const selected = accounts.find(account => account.active)
  const remaining = label => selected?.windows.find(w => w.label === label)?.left ?? null
  return { accounts, ring: { fiveHour: remaining('5-hour limit'), weekly: remaining('Weekly limit') } }
}

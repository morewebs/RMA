// What a plan's usage windows mean: how much is left now, how old the numbers
// are and when they start over. The rules are adapted from Coucou (MIT, see
// THIRD-PARTY_NOTICES.md). Times are milliseconds, as GET /app-usage sends them.

import { dayMonth, formatDate, t, weekdayShort } from './i18n/index.js'

export const resetPassed = (window, now) => window.reset != null && window.reset <= now

// A window that has started over holds nothing yet, whatever the last answer said.
export const effectiveLeft = (window, now) => (resetPassed(window, now) ? 100 : window.left)

export const isWeekly = (label) => String(label).startsWith('Weekly')

/** Percent used of whichever main window is closer to running out, or null. */
export function dominantUsed(account, now) {
  const used = (account?.windows ?? [])
    .filter((w) => ['5-hour limit', 'Weekly', 'Weekly limit'].includes(w.label) && Number.isFinite(w.left))
    .map((w) => 100 - effectiveLeft(w, now))
  return used.length ? Math.max(...used) : null
}

export function ageLabel(updatedAt, now) {
  if (!Number.isFinite(updatedAt)) return null
  const seconds = Math.max(0, Math.floor((now - updatedAt) / 1000))
  if (seconds < 60) return t('updated just now')
  if (seconds < 3600) return t('updated {n} min ago', { n: Math.floor(seconds / 60) })
  return t('updated {n} h ago', { n: Math.floor(seconds / 3600) })
}

export const isStale = (updatedAt, now, age = 60_000) => !Number.isFinite(updatedAt) || now - updatedAt >= age

export function weeklyResetLabel(reset) {
  if (!Number.isFinite(reset)) return null
  const date = new Date(reset)
  return t('Resets {weekday} {time}', {
    weekday: weekdayShort(date.getDay()),
    time: formatDate(date, { hour: 'numeric', minute: '2-digit' }),
  })
}

/** Codex's free limit resets: `{ available, expires_at }`, or null if it said nothing. */
export function codexResetsLabel(resets, { checked = true } = {}) {
  if (!checked) return t('Checking...')
  if (!Number.isInteger(resets?.available)) return t('Not reported')
  const count = t('{count} available', { count: resets.available })
  if (resets.available <= 0 || !Number.isFinite(resets.expires_at)) return count
  const date = new Date(resets.expires_at)
  return `${count} · ${t('until {date}', { date: dayMonth(date.getMonth(), date.getDate()) })}`
}

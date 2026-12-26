// When a rule will next fire, from the same local calendar the daemon's
// engine reads. A rule on the clock names its time and its days; an interval counts
// from the run it last recorded, or from its creation. An overdue interval
// is due on the engine's next tick, so it says so rather than naming a time
// in the past.

import { clockSchedule } from './automation.js'

const TIME = new Intl.DateTimeFormat(undefined, { hour: '2-digit', minute: '2-digit' })
const DAY = new Intl.DateTimeFormat(undefined, { month: 'short', day: 'numeric' })

// A stamp from storage: a number in one version, the digits a JSON echo made
// in another. Zero, a non-number and a non-finite value are not a time.
function stamp(value) {
  if (value == null || value === '') return null
  const n = Number(value)
  return Number.isFinite(n) && n > 0 ? n : null
}

// The moment a clock time comes on one day, the way the engine reads it. The
// clocks can skip that time in spring: it is then the first one after it, a
// quarter of an hour at a time. In autumn a time comes twice, and it is the
// first of the two.
function momentOn(day, hour, minute) {
  for (let quarter = 0; quarter < 12; quarter += 1) {
    const total = hour * 60 + minute + quarter * 15
    const at = new Date(day.getFullYear(), day.getMonth(), day.getDate(), 0, total)
    if (at.getHours() * 60 + at.getMinutes() === total % 1440) return at.getTime()
  }
  return null
}

/**
 * The rule's next scheduled fire in milliseconds, or null when it has none:
 * a webhook, a disabled rule, an unreadable time, or an interval whose base
 * was never recorded.
 */
export function nextRunAt(rule, now = Date.now()) {
  if (rule?.enabled === false || rule?.runs?.[0]?.status === 'running') return null
  const trigger = rule?.trigger
  if (trigger?.kind !== 'schedule') return null
  if (trigger.once_at != null) return stamp(trigger.once_at)
  if (trigger.every_minutes != null) {
    const every = Number(trigger.every_minutes)
    if (!Number.isFinite(every) || every <= 0) return null
    const base = stamp(rule.last_run) ?? stamp(rule.created_at)
    if (base == null) return null
    return base + every * 60_000
  }
  const clock = clockSchedule(trigger)
  if (!clock) return null
  const [hour, minute] = clock.time.split(':').map(Number)
  const today = new Date(now)
  // A minute that has passed is not today's any more, so the search goes on to
  // the same day a week from now.
  for (let ahead = 0; ahead <= 7; ahead += 1) {
    const day = new Date(today.getFullYear(), today.getMonth(), today.getDate() + ahead)
    if (!clock.days.includes(day.getDay())) continue
    const at = momentOn(day, hour, minute)
    if (at !== null && at > now) return at
  }
  return null
}

/**
 * One row fragment: a short relative sentence while the fire is near, the
 * wall-clock time otherwise, and "due now" for an interval already past.
 * Null means there is nothing true to say.
 */
export function nextRunLabel(rule, now = Date.now()) {
  const at = nextRunAt(rule, now)
  if (at == null) return null
  if (at <= now) return 'due now'
  const minutes = Math.ceil((at - now) / 60_000)
  if (minutes < 60) return `next in ${minutes} min`
  const next = new Date(at)
  const today = new Date(now)
  const clock = TIME.format(next)
  return next.toDateString() === today.toDateString()
    ? `next ${clock}`
    : `next ${DAY.format(next)}, ${clock}`
}

export function nextScheduledRule(rules, canRun, now = Date.now()) {
  let next = null
  for (const rule of rules) {
    if (!canRun(rule)) continue
    const at = nextRunAt(rule, now)
    if (at != null && (!next || at < next.at)) next = { rule, at }
  }
  return next
}

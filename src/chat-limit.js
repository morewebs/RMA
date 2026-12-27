// What a chat stopped by its App's limit says, and where it can go on.

import { tightestLimit } from './app-usage.js'

const MINUTE = 60_000
const DAY = 24 * 60 * MINUTE

const CLOCK = new Intl.DateTimeFormat(undefined, { hour: '2-digit', minute: '2-digit' })
const WEEKDAY = new Intl.DateTimeFormat(undefined, { weekday: 'long' })
const DATE = new Intl.DateTimeFormat(undefined, { month: 'short', day: 'numeric' })

/** "15:00" today, "Monday 15:00" this week, "Jan 9, 15:00" after that. */
export function limitClock(at, now = Date.now()) {
  const time = CLOCK.format(at)
  if (new Date(at).toDateString() === new Date(now).toDateString()) return time
  return at - now < 6 * DAY ? `${WEEKDAY.format(at)} ${time}` : `${DATE.format(at)}, ${time}`
}

/** `at` goes after a clock time and "on" before a day. */
export const limitWhen = (at, now = Date.now()) => (new Date(at).toDateString() === new Date(now).toDateString() ? `at ${limitClock(at, now)}` : `on ${limitClock(at, now)}`)

/** The line over the message box. */
export function limitLine(limit, appName, now = Date.now()) {
  if (!limit) return ''
  const { reset, next } = limit
  const reached = `${appName}’s limit is reached.`
  if (next) return `${reached} This chat goes on ${next.at - now < MINUTE ? 'in a moment' : limitWhen(next.at, now)}.`
  if (!reset) return `${reached} It did not say when it resets.`
  return reset <= now ? `${appName}’s limit has reset.` : `${reached} It resets ${limitWhen(reset, now)}.`
}

/** What the button that waits for the reset says, or null when nobody knows the time. */
export function laterLabel(limit, now = Date.now()) {
  if (!limit?.reset || limit.next) return null
  return limit.reset <= now ? 'Continue' : `Continue ${limitWhen(limit.reset, now)}`
}

/** The App to offer first: the last one used that has room. They come newest used first. */
export function firstWithRoom(apps) {
  const free = (apps ?? []).filter((app) => !app.full)
  return free.find((app) => app.used) ?? free[0] ?? null
}

/** What an App's row says about its limit. Null: nothing is known. */
export function roomWords(app, now = Date.now()) {
  if (app.full) return app.reset > now ? `Full, resets ${limitWhen(app.reset, now)}` : 'Full'
  return Number.isFinite(app.left) ? `${app.left}% left` : null
}

/** The same for a row of `usageView`. Limits of some models only say nothing about the App. */
export function accountRoom(account, now = Date.now()) {
  const tightest = tightestLimit((account?.windows ?? []).filter((w) => w.group === null))
  return tightest && roomWords({ left: tightest.left, reset: tightest.reset, full: tightest.left <= 0 }, now)
}

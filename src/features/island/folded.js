// What the folded island shows: one short line, or the face, or nothing.

import { formatDate, t, tn } from '../../i18n/index.js'

export const FOLDED_STYLES = ['companion', 'time', 'datetime', 'usage', 'playing', 'empty', 'nothing']
export const foldedStyle = (raw) => (FOLDED_STYLES.includes(raw) ? raw : 'companion')

/** The words and 16 px each side, plus room for a dot or a note, from 80 to 280. */
export const foldedWidth = (textWidth, extras = 0) => Math.max(80, Math.min(280, Math.ceil(textWidth) + 32 + extras))

const TIME = { hour: '2-digit', minute: '2-digit' }
const DAY = { weekday: 'short', day: 'numeric', month: 'short' }
const write = (date, options, locale) =>
  (locale ? new Intl.DateTimeFormat(locale, options).format(date) : formatDate(date, options))

export const clockText = (now, locale) => write(now, TIME, locale)
export const dateTimeText = (now, locale) => `${write(now, DAY, locale)}  ${write(now, TIME, locale)}`

/** The more used of the limit windows, in percent; a window past its reset counts as unused. */
export function dominantUsed(windows, now = Date.now()) {
  const used = (windows ?? []).filter((w) => Number.isFinite(w.left))
    .map((w) => (w.reset != null && w.reset <= now ? 0 : Math.max(0, Math.min(100, 100 - w.left))))
  return used.length ? Math.round(Math.max(...used)) : null
}

export function usageBand(used) {
  if (used == null) return 'unknown'
  if (used < 50) return 'green'
  return used < 80 ? 'amber' : 'red'
}

/** Unknown usage and nothing playing both fall back to the time, so it is never blank by surprise. */
export function foldedText(style, { now = new Date(), locale, usage = null, playing = null } = {}) {
  const plain = (text) => ({ text, dot: null, note: false })
  if (style === 'datetime') return plain(dateTimeText(now, locale))
  if (style === 'usage' && usage?.used != null) {
    return { text: t('{app} {left}% left', { app: usage.app, left: 100 - usage.used }), dot: usageBand(usage.used), note: false }
  }
  if (style === 'playing' && playing?.title) {
    return { text: [playing.title, playing.artist].filter(Boolean).join(' - '), dot: null, note: true }
  }
  return plain(clockText(now, locale))
}

function statusWords({ connected, waiting, working }) {
  if (connected === null) return ''
  if (!connected) return t('Connecting')
  if (waiting) return tn('{count} needs you', '{count} need you', waiting)
  if (working) return tn('{count} working', '{count} working', working)
  return t('Idle')
}

/**
 * The compact island has room for one of the two. The clock wins while there
 * is nothing to read; the faces' dots still show who is working.
 */
export function compactWords(chats, clock) {
  const urgent = chats.connected !== true || chats.waiting > 0
  return clock && !urgent ? { label: '', clock } : { label: statusWords(chats), clock: null }
}

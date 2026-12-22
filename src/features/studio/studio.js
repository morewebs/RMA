// The Studio's rules: where the companion stands, what the window shows, the
// plant and today's numbers. Pure.
//
// The room rules are adapted from MIT-licensed code, see
// THIRD-PARTY_NOTICES.md.

import { t } from '../../i18n/index.js'
import { dayKey, mergedSeconds } from '../../recap-summary.js'
import { canonical } from '../../status-words.js'

export const HISTORY_DAYS = 84
export const WALK_SPEED = 320
export const CODE_EVERY = 0.22

/** The door first (someone waits), then the desk, then the bed. */
export function spot({ waiting, busy, useDoor = true }) {
  if (waiting && useDoor) return 'door'
  return waiting || busy ? 'desk' : 'bed'
}

const DESK_FACES = new Set(['running', 'thinking', 'searching', 'approval', 'question'])

/** The face it makes where it stands. */
export function face(where, { requestKind = null, focusState = 'idle' } = {}) {
  if (where === 'door') return requestKind === 'question' ? 'question' : 'approval'
  if (where === 'bed') return 'asleep'
  return DESK_FACES.has(focusState) ? focusState : 'running'
}

export const isBusyRow = (row) => ['starting', 'working'].includes(canonical(row.status))

/** A step toward `target` at walking speed; answers the new x and whether it still walks. */
export function walk(x, target, dt) {
  const left = target - x
  const step = WALK_SPEED * dt
  if (Math.abs(left) <= step) return { x: target, moving: false }
  return { x: x + Math.sign(left) * step, moving: true }
}

/** The worst news wins. `deploys` are states, newest first, cancelled ones left out. */
export function weather(ci = [], deploys = []) {
  const last = deploys.find((d) => d.toUpperCase() !== 'CANCELED')?.toUpperCase()
  if (last === 'ERROR') return 'storm'
  if (ci.includes('failure')) return 'rain'
  if (ci.includes('pending') || ['BUILDING', 'QUEUED', 'INITIALIZING'].includes(last)) return 'cloudy'
  return ci.includes('success') || last === 'READY' ? 'sun' : 'clear'
}

/** Night from 20:00 to 06:59. */
export const isNight = (hour) => hour >= 20 || hour < 7

/** Days in a row with agent work, ending today, or yesterday while today has none yet. */
export function streak(days, today) {
  const worked = new Set(days.map(dayKey))
  const back = (d) => new Date(d.getFullYear(), d.getMonth(), d.getDate() - 1)
  let day = new Date(today.getFullYear(), today.getMonth(), today.getDate())
  if (!worked.has(dayKey(day))) day = back(day)
  let count = 0
  while (worked.has(dayKey(day))) {
    count++
    day = back(day)
  }
  return count
}

export function plant(days) {
  if (days < 1) return 'seed'
  if (days < 3) return 'sprout'
  return days < 7 ? 'leafy' : 'bloom'
}

/** Today so far, from the recap history. Null history answers null: never a guess. */
export function today(history, now) {
  if (!history) return null
  const key = dayKey(now)
  const isToday = (seconds) => dayKey(new Date(seconds * 1000)) === key
  const turns = history.turns ?? []
  const decisions = (history.decisions ?? []).filter((d) => isToday(d.date))
  return {
    // Parallel work counts once.
    minutes: Math.floor(mergedSeconds(turns.filter((x) => isToday(x.start))) / 60),
    allowed: decisions.filter((d) => d.decision === 'allow' || d.decision === 'always').length,
    denied: decisions.filter((d) => d.decision === 'deny').length,
    streak: streak(turns.map((x) => new Date(x.start * 1000)), now),
  }
}

export function codedLabel(minutes) {
  const m = Math.max(0, Math.floor(minutes))
  if (m < 60) return t('{minutes} min', { minutes: m })
  return t('{hours} h {minutes}', { hours: Math.floor(m / 60), minutes: String(m % 60).padStart(2, '0') })
}

// ---- the frames on the wall (no services client feeds them yet) ----

export const TOOL_IDS = ['stripe', 'github', 'vercel', 'n8n', 'calcom']

const sameDay = (ms, now) => dayKey(new Date(ms)) === dayKey(now)

/** Amounts in the smallest unit; only today's succeeded payments. */
export const paidToday = (payments, now) =>
  payments.filter((p) => p.succeeded && sameDay(p.createdAt, now)).reduce((sum, p) => sum + p.amount, 0)

export function shortCount(n) {
  if (n < 1000) return String(n)
  const k = n / 1000
  const text = k < 10 ? k.toFixed(1) : k.toFixed(0)
  return `${text.endsWith('.0') ? text.slice(0, -2) : text}k`
}

export function deploysToday(deploys, now) {
  const mine = (deploys ?? []).filter((d) => d.state !== 'CANCELED' && sameDay(d.createdAt, now))
  return mine.length ? `${mine.filter((d) => d.state === 'READY').length} / ${mine.length}` : '–'
}

/** One slot per tool in order; null leaves the frame empty (not connected, or hidden). */
export const frameSlots = (connected, hidden) => TOOL_IDS.map((id) => (connected.has(id) && !hidden.has(id) ? id : null))

export const hiddenTools = (raw) => new Set(String(raw ?? '').split(',').map((s) => s.trim()).filter(Boolean))
export const hiddenToolsRaw = (set) => [...set].sort().join(',')

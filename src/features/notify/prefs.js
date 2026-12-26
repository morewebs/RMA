// What the person wants to be told about, and when to be left alone. Its own
// localStorage key, read at the moment of use so every window agrees.

import { KINDS, kindById } from './kinds.js'

export const NOTIFY_KEY = 'openremote-notify'

// Push leaves the computer, so it starts off. Whether a kind rings is its
// sound's own switch, beside these in Settings > Notifications.
export const CHANNEL_DEFAULTS = Object.freeze({ toast: true, os: true, island: true, push: false })

export const QUIET_STEP = 30
export const QUIET_DEFAULT = Object.freeze({ on: false, from: 22 * 60, to: 8 * 60 })

export const quietTimes = () => Array.from({ length: (24 * 60) / QUIET_STEP }, (_, i) => i * QUIET_STEP)

const isTime = (value) => Number.isInteger(value) && value >= 0 && value < 24 * 60 && value % QUIET_STEP === 0

/** Minutes of local time; the hours may cross midnight, equal ends mean never. */
export function isQuietAt(quiet, date) {
  if (!quiet?.on || quiet.from === quiet.to) return false
  const at = date.getHours() * 60 + date.getMinutes()
  return quiet.from < quiet.to ? at >= quiet.from && at < quiet.to : at >= quiet.from || at < quiet.to
}

function parse(raw) {
  let stored = null
  try {
    stored = JSON.parse(raw ?? 'null')
  } catch {
    stored = null
  }
  const kinds = {}
  for (const { id } of KINDS) {
    const channels = {}
    for (const [channel, fallback] of Object.entries(CHANNEL_DEFAULTS)) {
      const value = stored?.kinds?.[id]?.[channel]
      channels[channel] = typeof value === 'boolean' ? value : fallback
    }
    kinds[id] = Object.freeze(channels)
  }
  const quiet = stored?.quiet
  return Object.freeze({
    cards: stored?.cards !== false,
    system: stored?.system !== false,
    kinds: Object.freeze(kinds),
    quiet: Object.freeze({
      on: quiet?.on === true,
      from: isTime(quiet?.from) ? quiet.from : QUIET_DEFAULT.from,
      to: isTime(quiet?.to) ? quiet.to : QUIET_DEFAULT.to,
    }),
  })
}

export function createNotifyStore({ storage, events = null }) {
  const listeners = new Set()
  let seen
  let value = null

  function read() {
    let raw = null
    try {
      raw = storage?.getItem(NOTIFY_KEY) ?? null
    } catch {
      raw = null
    }
    if (!value || raw !== seen) {
      seen = raw
      value = parse(raw)
    }
    return value
  }

  const tell = () => { for (const listener of [...listeners]) listener() }

  // False when storage refused, so a switch never shows what was not kept.
  function write(partial) {
    try {
      if (!storage) return false
      storage.setItem(NOTIFY_KEY, JSON.stringify({ ...read(), ...partial }))
    } catch {
      return false
    }
    tell()
    return true
  }

  events?.addEventListener('storage', (event) => { if (event.key === NOTIFY_KEY || event.key === null) tell() })

  return {
    read,
    setCards: (on) => write({ cards: on === true }),
    setSystem: (on) => write({ system: on === true }),
    setKind(id, channel, on) {
      if (!kindById(id) || !Object.hasOwn(CHANNEL_DEFAULTS, channel)) return false
      const { kinds } = read()
      return write({ kinds: { ...kinds, [id]: { ...kinds[id], [channel]: on === true } } })
    },
    setQuiet: (partial) => write({ quiet: { ...read().quiet, ...partial } }),
    subscribe(listener) {
      listeners.add(listener)
      return () => listeners.delete(listener)
    },
  }
}

// Notifications used to have a sound switch per kind of its own, beside the
// one in Sounds. A kind switched off there keeps its sound off here, once.
export function moveSoundSwitches(storage, sounds) {
  try {
    const stored = JSON.parse(storage?.getItem(NOTIFY_KEY) ?? 'null')
    const kinds = Object.entries(stored?.kinds ?? {})
    if (!kinds.some(([, channels]) => typeof channels?.sound === 'boolean')) return
    for (const [id, channels] of kinds) {
      const kind = kindById(id)
      if (kind?.listed && kind.cue && channels?.sound === false && !sounds.setCue(kind.cue, false)) return
      delete channels?.sound
    }
    storage.setItem(NOTIFY_KEY, JSON.stringify(stored))
  } catch {
    /* damaged or refusing storage has nothing to move */
  }
}

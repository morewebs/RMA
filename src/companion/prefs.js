// The companion's choices, kept by this console: how it looks and where it may
// move. Each field is read on its own, so one damaged value never takes the
// others with it.

const KEY = 'openremote-companion'

export const DEFAULTS = Object.freeze({ look: 'auto', headers: true, studio: false, door: true, dayNight: true })

const listeners = new Set()
let cache = null

const storage = () => globalThis.localStorage

export function readPrefs(store = storage()) {
  let raw = {}
  try {
    raw = JSON.parse(store.getItem(KEY) ?? '{}') ?? {}
  } catch {
    raw = {}
  }
  return Object.fromEntries(Object.entries(DEFAULTS).map(([key, fallback]) => [
    key, typeof raw[key] === typeof fallback ? raw[key] : fallback,
  ]))
}

export function companionPrefs() {
  cache ??= readPrefs()
  return cache
}

/** Answers whether the write was kept; what is shown changes only if it was. */
export function setCompanionPrefs(partial, store = storage()) {
  const next = { ...readPrefs(store), ...partial }
  try {
    store.setItem(KEY, JSON.stringify(next))
  } catch {
    return false
  }
  cache = next
  for (const fn of [...listeners]) fn()
  return true
}

export function subscribePrefs(fn) {
  listeners.add(fn)
  // Another window of this console may change them.
  const other = (event) => {
    if (event.key !== KEY) return
    cache = null
    fn()
  }
  globalThis.addEventListener?.('storage', other)
  return () => {
    listeners.delete(fn)
    globalThis.removeEventListener?.('storage', other)
  }
}

// Which built-in plugins the person turned on or off. Only their own choices
// are kept, so a plugin nobody touched follows the default its plugin.js has.

export const BUILT_IN_KEY = 'openremote-built-in-plugins'

const isObject = (value) => value !== null && typeof value === 'object' && !Array.isArray(value)

export function createBuiltInStore({ registry, storage = null, events = null }) {
  const listeners = new Set()
  let seen
  let value = null

  // A plugin another version of RMA has keeps its choice (`kept`).
  function parse(raw) {
    let kept = {}
    try {
      const stored = JSON.parse(raw ?? 'null')
      if (isObject(stored)) kept = stored
    } catch {
      /* damaged storage reads as no choice */
    }
    const on = Object.fromEntries(registry.plugins.map(({ id, on: byDefault }) =>
      [id, Object.hasOwn(kept, id) && typeof kept[id] === 'boolean' ? kept[id] : byDefault]))
    return { kept, on: Object.freeze(on) }
  }

  function load() {
    let raw = null
    try {
      raw = storage?.getItem(BUILT_IN_KEY) ?? null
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

  events?.addEventListener('storage', (event) => { if (event.key === BUILT_IN_KEY || event.key === null) tell() })

  return {
    /** { [id]: on }, the same object until a choice changes. */
    read: () => load().on,
    /** False when storage refused, so a switch never shows what was not kept. */
    set(id, on) {
      if (!registry.byId.has(id)) return false
      try {
        if (!storage) return false
        storage.setItem(BUILT_IN_KEY, JSON.stringify({ ...load().kept, [id]: on === true }))
      } catch {
        return false
      }
      tell()
      return true
    },
    subscribe(listener) {
      listeners.add(listener)
      return () => listeners.delete(listener)
    },
  }
}

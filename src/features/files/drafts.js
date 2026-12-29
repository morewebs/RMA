// Text that was typed into a file and not saved yet. It stays through closing
// the file and reloading the page, and ends with the window.

const PREFIX = 'openremote-files-draft:'
const STORED = 512 * 1024

export function createDrafts(storage) {
  const held = new Map()
  const listeners = new Set()
  const keyOf = (machine, path) => `${machine}\n${path}`
  let version = 0
  const tell = () => { version += 1; for (const listener of listeners) listener() }
  const stored = (key) => {
    try {
      const draft = JSON.parse(storage().getItem(PREFIX + key))
      return typeof draft?.content === 'string' ? draft : null
    } catch { return null }
  }
  return {
    /** Moves whenever a file gets a draft or loses it. */
    get version() { return version },
    read(machine, path) {
      const key = keyOf(machine, path)
      if (!held.has(key)) held.set(key, stored(key))
      return held.get(key)
    },
    /** `draft` is `{ content, stamp }`: the text, and what the file held when it was read. */
    write(machine, path, draft) {
      const key = keyOf(machine, path)
      const had = Boolean(this.read(machine, path))
      held.set(key, draft)
      try {
        if (draft && draft.content.length <= STORED) storage().setItem(PREFIX + key, JSON.stringify(draft))
        else storage().removeItem(PREFIX + key)
      } catch { /* storage full or unavailable: this window still has it */ }
      if (had !== Boolean(draft)) tell()
    },
    subscribe(listener) {
      listeners.add(listener)
      return () => listeners.delete(listener)
    },
    forget() {
      held.clear()
      try {
        for (const key of Object.keys(storage())) if (key.startsWith(PREFIX)) storage().removeItem(key)
      } catch { /* storage unavailable */ }
      tell()
    },
  }
}

export const drafts = createDrafts(() => globalThis.sessionStorage)

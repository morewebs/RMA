// Which chats are in front of the person. Only one window of the console can
// have the focus, so one shared record is enough: the focused window writes
// the chats it shows, and takes them back when it loses the focus. A window can
// close without saying so, so a record counts only while it is kept fresh.

export const LOOKING_KEY = 'openremote-looking'
// Every window that is not hidden also says what it shows, focused or not: a
// card about a chat that is on screen somewhere would only cover it.
export const SHOWN_KEY = 'openremote-shown'
export const BEAT_MS = 5000
export const STALE_MS = 15_000

export function createPresence({ storage, owner, isFocused, isHidden = () => false, now = () => Date.now() }) {
  let shown = new Set()

  const listeners = new Set()

  const parsed = (key) => {
    try {
      return JSON.parse(storage?.getItem(key) ?? 'null')
    } catch {
      return null
    }
  }
  const record = () => parsed(LOOKING_KEY)

  // The other windows' records that are still fresh.
  const others = () => Object.fromEntries(Object.entries(parsed(SHOWN_KEY) ?? {})
    .filter(([id, entry]) => id !== owner && now() - entry?.at < STALE_MS && Array.isArray(entry.chats)))

  function writeShown(gone = false) {
    const windows = others()
    if (!gone && shown.size && !isHidden()) windows[owner] = { chats: [...shown], at: now() }
    try {
      if (Object.keys(windows).length) storage?.setItem(SHOWN_KEY, JSON.stringify(windows))
      else storage?.removeItem(SHOWN_KEY)
    } catch {
      /* without storage each window only knows its own chats */
    }
  }

  const onScreen = (id) => (!isHidden() && shown.has(id)) || Object.values(others()).some((entry) => entry.chats.includes(id))

  const changed = () => { for (const fn of [...listeners]) fn(onScreen) }

  function publish() {
    writeShown()
    if (!isFocused()) return
    try {
      storage?.setItem(LOOKING_KEY, JSON.stringify({ owner, chats: [...shown], at: now() }))
    } catch {
      /* without storage each window only knows its own chats */
    }
  }

  function release() {
    try {
      if (record()?.owner === owner) storage?.removeItem(LOOKING_KEY)
    } catch {
      /* nothing was written either */
    }
  }

  return {
    publish,
    release,
    show(ids) {
      shown = new Set(ids)
      publish()
      changed()
    },
    /** This window closes. */
    leave() {
      release()
      writeShown(true)
    },
    /** Whether any window that is not hidden shows the chat. */
    onScreen,
    /** Another window's record changed. */
    changed,
    /** `fn(onScreen)` runs each time a window shows other chats. */
    onShown(fn) {
      listeners.add(fn)
      return () => listeners.delete(fn)
    },
    sees(id) {
      if (isFocused()) return shown.has(id)
      const other = record()
      return other?.owner !== owner && now() - other?.at < STALE_MS
        && Array.isArray(other?.chats) && other.chats.includes(id)
    },
  }
}

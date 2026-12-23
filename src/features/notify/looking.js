// Which chats are in front of the person. Only one window of the console can
// have the focus, so one shared record is enough: the focused window writes
// the chats it shows, and takes them back when it loses the focus. A window can
// close without saying so, so a record counts only while it is kept fresh.

export const LOOKING_KEY = 'openremote-looking'
export const BEAT_MS = 5000
export const STALE_MS = 15_000

export function createPresence({ storage, owner, isFocused, now = () => Date.now() }) {
  let shown = new Set()

  const record = () => {
    try {
      return JSON.parse(storage?.getItem(LOOKING_KEY) ?? 'null')
    } catch {
      return null
    }
  }

  function publish() {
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
    },
    sees(id) {
      if (isFocused()) return shown.has(id)
      const other = record()
      return other?.owner !== owner && now() - other?.at < STALE_MS
        && Array.isArray(other?.chats) && other.chats.includes(id)
    },
  }
}

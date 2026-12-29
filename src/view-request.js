// A request to a view that may not be open yet. The sender stages it and asks
// the shell for the view in the same press; the view collects it as it mounts,
// or hears it at once when it is already open (it can sit in a split pane).
//
// A staged request does not wait forever. One nobody collected inside its
// lifetime means the switch never landed (a crash, a reload that lost the
// shell's state, a phone), and delivering it on a much later visit would look
// like the view acting on its own.
export const VIEW_REQUEST_MS = 30_000

export function createViewRequest() {
  let pending = null // { value, expires } while no view is listening
  const listeners = new Set()
  return {
    send(value, now = Date.now()) {
      if (!value) return
      if (listeners.size === 0) {
        pending = { value, expires: now + VIEW_REQUEST_MS }
        return
      }
      for (const fn of listeners) fn(value)
    },
    /** Whether something is staged that no view has collected yet. */
    waiting(now = Date.now()) {
      return Boolean(pending && now < pending.expires)
    },
    /** Collect what was staged before the view mounted, once; null if none. */
    take(now = Date.now()) {
      const held = pending
      pending = null
      return held && now < held.expires ? held.value : null
    },
    /** Follow requests while the view is open. Returns the undo. */
    follow(fn) {
      listeners.add(fn)
      return () => listeners.delete(fn)
    },
  }
}

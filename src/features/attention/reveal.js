// Asks a step of a chat to show its file change, from outside the transcript:
// the latest-change key, or a click on a row's edit line. A request is applied
// once by the card it names, so a card mounted later is left as it is.

export function createReveal() {
  let asked = null
  const onScreen = new Map()
  const listeners = new Set()
  const set = (next) => {
    asked = next
    for (const listener of [...listeners]) listener()
  }
  return {
    read: () => asked,
    open: (id) => set({ id, open: true }),
    /** Closes the change when a card of the step shows it, else opens it. */
    toggle: (id) => set({ id, open: !onScreen.has(id) }),
    done: (request) => { if (request === asked) set(null) },
    /** A card of the step is open. Returns how to say it no longer is. */
    shown(id) {
      onScreen.set(id, (onScreen.get(id) ?? 0) + 1)
      return () => {
        const left = onScreen.get(id) - 1
        if (left > 0) onScreen.set(id, left)
        else onScreen.delete(id)
      }
    },
    subscribe(listener) {
      listeners.add(listener)
      return () => listeners.delete(listener)
    },
  }
}

export const revealStore = createReveal()

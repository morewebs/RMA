// Which step of a chat is opened to its file change from outside the
// transcript: the latest-change key, or a click on a row's edit line.

export function createReveal() {
  let wanted = null
  const listeners = new Set()
  const set = (id) => {
    wanted = id
    for (const listener of [...listeners]) listener()
  }
  return {
    read: () => wanted,
    set,
    /** Opens the step, or closes it when it is the one already open. */
    toggle: (id) => set(wanted === id ? null : id),
    subscribe(listener) {
      listeners.add(listener)
      return () => listeners.delete(listener)
    },
  }
}

export const revealStore = createReveal()

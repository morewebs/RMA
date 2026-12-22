// Whether the sample chats are showing. Held in memory only, so a restart is
// back to the real thing.

let open = false
const listeners = new Set()

function set(next) {
  open = next
  for (const listener of [...listeners]) listener()
}

export const sampleChats = {
  read: () => open,
  start: () => set(true),
  stop: () => set(false),
  subscribe(listener) {
    listeners.add(listener)
    return () => listeners.delete(listener)
  },
}

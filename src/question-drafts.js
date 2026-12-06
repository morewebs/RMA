// Unsent question answers are local and in memory, even for synced chats.
// Switching views or opening a second pane must not reset them. A bounded
// cache keeps closed chats from holding custom text indefinitely.
export function createQuestionDrafts(limit = 50) {
  const drafts = new Map()
  const listeners = new Set()
  const notify = () => listeners.forEach((listener) => listener())
  return {
    read: (id) => drafts.get(id),
    write(id, update) {
      const draft = update(drafts.get(id))
      drafts.delete(id)
      drafts.set(id, draft)
      if (drafts.size > limit) drafts.delete(drafts.keys().next().value)
      notify()
    },
    clear(id) {
      if (drafts.delete(id)) notify()
    },
    subscribe(listener) {
      listeners.add(listener)
      return () => listeners.delete(listener)
    },
  }
}

export const questionDrafts = createQuestionDrafts()

// The chats made in this window, and which session lists are too old to know
// them. A list is a snapshot of the moment it was asked for: one asked for
// before a chat was made and answered after it says nothing about that chat,
// and must not take it off the screen. A list asked for later decides about it
// like any other.

export function createMadeChats() {
  const made = new Map()
  let count = 0
  return {
    add(id) { if (!made.has(id)) made.set(id, ++count) },
    /// The moment a list is asked for, to give to `after` with its answer.
    now: () => count,
    /// Whether this chat was made after that moment.
    after: (id, asked) => (made.get(id) ?? 0) > asked,
  }
}

/// A list with the rows it is too old to know kept from the one on screen. A
/// row already taken away here stays away.
export function withLate(list, current, isLate) {
  const late = current.filter(isLate)
  if (!late.length) return list
  const listed = new Set(list.map((row) => row.id))
  const kept = late.filter((row) => !listed.has(row.id))
  return kept.length ? [...kept, ...list] : list
}

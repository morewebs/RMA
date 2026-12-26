// When the web console shows its chats, as pure rules.
//
// A row appears once its name, App and project are known, and never moves
// because they came late. A current computer says them in its list. An older
// one keeps them in each chat's log, so those are read first, a few at a time.
// The list waits a moment for them. What is still missing then stays out of the
// list until the person asks for it.

/// How long the list waits, and how many logs are read at once, over all the
/// computers together.
export const SETTLE_MS = 5000
export const READS_AT_ONCE = 6
/// A log that could not be read waits this long before its next try.
export const RETRY_MS = 20000

/// The logs to read now, the ones the person will look for first: `first`
/// holds the ids of pins and of the chat in the address, the rest go newest
/// first, and `last` (the archived ones) after all of them. One that is being
/// read or was just tried is left alone.
export function detailQueue(rows, { known, reading = new Set(), readAt = new Map(), first = [], last = new Set(), now = Date.now() }) {
  const at = new Map(first.map((id, i) => [id, i]))
  const rank = (row) => at.get(row.id) ?? (last.has(row.id) ? Number.MAX_VALUE : first.length)
  const made = (row) => row.created_at ?? row.updatedAt ?? 0
  return rows
    .filter((row) => row.executor && !known(row) && !reading.has(row.id)
      && !(now - (readAt.get(row.id) ?? Number.NEGATIVE_INFINITY) < RETRY_MS))
    .sort((a, b) => rank(a) - rank(b) || made(b) - made(a) || (a.id < b.id ? -1 : 1))
}

/// The chats every list may hold. Until the list opens that is only a chat
/// started here, so rows never arrive in batches; afterwards it is every chat
/// that has its name.
export function listedChats(sessions, { open, madeHere = () => false }) {
  const listed = (row) => !row.detailsPending && (open || madeHere(row.id))
  return sessions.every(listed) ? sessions : sessions.filter(listed)
}

/// Decides when the list opens, and which chats are late for it.
export function createListGate({ wait = SETTLE_MS } = {}) {
  let since = null
  let unheard = null
  let late = new Set()
  return {
    /// One round: the chats listed, whether each is known, the computers asked
    /// and heard, and whether the projects they sort into are here.
    round({ rows, known, asked = [], heard = [], projects = true, now = Date.now() }) {
      since ??= now
      if (!unheard) {
        const ready = projects && asked.every((id) => heard.includes(id)) && rows.every(known)
        if (!ready && now - since < wait) return { open: false, late }
        unheard = new Set(asked.filter((id) => !heard.includes(id)))
        late = new Set(rows.filter((row) => !known(row)).map((row) => row.id))
        return { open: true, late }
      }
      // A computer that was too slow for the list brings all its chats at once.
      for (const id of heard) {
        if (!unheard.delete(id)) continue
        late = new Set([...late, ...rows.filter((row) => row.source === id).map((row) => row.id)])
      }
      const listed = new Set(rows.map((row) => row.id))
      if ([...late].some((id) => !listed.has(id))) late = new Set([...late].filter((id) => listed.has(id)))
      return { open: true, late }
    },
    show() { late = new Set() },
    late: () => late,
    isOpen: () => unheard != null,
  }
}

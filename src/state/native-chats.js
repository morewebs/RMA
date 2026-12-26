const PATTERN = /^native-[a-f0-9]{32}$/

export function isNativeChatId(value) {
  return typeof value === 'string' && PATTERN.test(value)
}

// These are rows only. A chat of another App enters the session reducer when it
// is continued, as an RMA chat of its own.
export function nativeChatIndex(rows, rmaSessions) {
  const known = new Set(rmaSessions.map(({ id }) => id))
  const sessions = []
  const links = new Map()
  const byId = new Map()
  for (const row of rows) {
    const id = 'native-' + row.id
    if (!isNativeChatId(id) || byId.has(id)) continue
    byId.set(id, row)
    if (row.rma_session_id && known.has(row.rma_session_id)) {
      links.set(row.rma_session_id, id)
    } else if (!row.managed) {
      // `managed`: the App's own history of a chat RMA has, which is on the
      // list already, or inside Bots.
      sessions.push({
        id, title: row.title, harness: row.app, workspace: row.cwd, status: 'idle',
        created_at: row.created_at, updated_at: row.updated_at, native: true, nativeArchived: row.archived,
      })
    }
  }
  return { sessions, links, byId }
}

const PATTERN = /^native-[a-f0-9]{32}$/

export function isNativeChatId(value) {
  return typeof value === 'string' && PATTERN.test(value)
}

// These are presentation rows only. They never enter the daemon's session
// reducer, process watchers, or execution actions.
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

export function appendNativeHistory(previous, incoming) {
  if (!incoming.length) return previous
  const items = new Map(previous.map((item) => [item.id, item]))
  for (const item of incoming) items.set(item.id, item)
  return [...items.values()].sort((a, b) => a.id - b.id)
}

export function shouldFollowLive({ scrollHeight, scrollTop, clientHeight }) {
  return scrollHeight - scrollTop - clientHeight <= 48
}

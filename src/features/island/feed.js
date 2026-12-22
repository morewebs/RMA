// The island's light view of the chats: the daemon's list, read again when the
// workspace stream says something changed, at most once a second. The island
// never mounts the console's state.

import { signalRows } from '../notify/signals.js'

export const MIN_GAP_MS = 1000
export const RETRY_MS = 3000
export const DEVICES_MS = 30_000

const waitsOnYou = (row) => Boolean(row.attention)
const isWorking = (row) => !waitsOnYou(row) && (row.status === 'working' || row.status === 'starting')

/** Waiting chats first, oldest first, then working ones, newest first. */
export function summarize(rows) {
  const here = rows.filter((row) => !row.archived && !row.offline && (waitsOnYou(row) || !row.child))
  const waiting = here.filter(waitsOnYou).sort((a, b) => (a.attention.since ?? 0) - (b.attention.since ?? 0))
  const working = here.filter(isWorking).sort((a, b) => b.updatedAt - a.updatedAt)
  return {
    rows: [...waiting, ...working].map((row) => ({
      id: row.id, title: row.title, harness: row.harness, waiting: waitsOnYou(row),
    })),
    waiting: waiting.length,
    working: working.length,
  }
}

export function createIslandFeed({
  connect,
  archived = () => new Set(),
  onSnapshot = () => {},
  onWork = () => {},
  now = () => Date.now(),
  setTimeout = (fn, ms) => globalThis.setTimeout(fn, ms),
  clearTimeout = (id) => globalThis.clearTimeout(id),
}) {
  let api = null
  let stop = null
  let epoch = 0
  let open = false
  let busy = false
  let again = false
  let lastAt = -Infinity
  let pending = null
  let retry = null
  let poll = null
  let sessions = []
  let devices = null
  let thisDevice = null
  let seen = null
  let last = { connected: false, rows: [], waiting: 0, working: 0 }

  const publish = (next) => {
    last = next
    onSnapshot(next)
  }

  const elsewhere = () => sessions.some((session) => session.executor)

  async function readDevices(run) {
    try {
      thisDevice ??= (await api.cloud())?.device?.id ?? null
      const list = (await api.cloudDevices())?.devices ?? []
      if (run === epoch) devices = list
    } catch {
      // Without the list another Machine's chats read as offline and stay out.
      if (run === epoch) devices ??= []
    }
  }

  function show() {
    const summary = summarize(signalRows({ sessions, chats: {}, archived: archived(), devices, thisDevice }))
    const ids = new Set(summary.rows.map((row) => `${row.id}:${row.waiting}`))
    const fresh = seen && [...ids].some((id) => !seen.has(id))
    seen = ids
    publish({ connected: true, ...summary })
    if (fresh) onWork()
  }

  async function fetch() {
    const run = epoch
    busy = true
    lastAt = now()
    try {
      const list = await api.sessions()
      if (run !== epoch) return
      sessions = list
      if (elsewhere() && devices === null) await readDevices(run)
      if (run !== epoch) return
      show()
    } catch {
      if (run !== epoch) return
      publish({ ...last, connected: false })
      // Slower than a change, so a daemon that keeps refusing is left in peace.
      pending ??= setTimeout(() => {
        pending = null
        fetch()
      }, RETRY_MS)
    } finally {
      if (run === epoch) {
        busy = false
        if (again) {
          again = false
          request()
        }
      }
    }
  }

  function request() {
    if (!api) return
    if (busy) {
      again = true
      return
    }
    const wait = lastAt + MIN_GAP_MS - now()
    if (wait <= 0 && pending === null) fetch()
    else {
      pending ??= setTimeout(() => {
        pending = null
        fetch()
      }, Math.max(0, wait))
    }
  }

  function close() {
    epoch += 1
    stop?.()
    stop = null
    api = null
    busy = false
    again = false
    for (const timer of [pending, retry]) if (timer !== null) clearTimeout(timer)
    pending = null
    retry = null
  }

  function lost() {
    close()
    publish({ ...last, connected: false })
    retry = setTimeout(() => {
      retry = null
      dial()
    }, RETRY_MS)
  }

  async function dial() {
    const run = epoch
    let next = null
    try {
      next = await connect()
    } catch {
      next = null
    }
    if (run !== epoch) return
    if (!next) {
      lost()
      return
    }
    api = next
    const mine = () => run === epoch
    stop = api.workspaceStream({
      path: '/stream',
      onRevision: () => { if (mine()) request() },
      onClose: () => { if (mine()) lost() },
    })
    request()
  }

  function watchDevices() {
    if (poll !== null) clearTimeout(poll)
    poll = setTimeout(async () => {
      poll = null
      await refreshDevices()
      if (open) watchDevices()
    }, DEVICES_MS)
  }

  async function refreshDevices() {
    if (!api || !elsewhere()) return
    const run = epoch
    await readDevices(run)
    if (run === epoch) show()
  }

  return {
    start: dial,
    stop: () => {
      open = false
      if (poll !== null) clearTimeout(poll)
      poll = null
      close()
    },
    setOpen(on) {
      if (on === open) return
      open = on
      if (poll !== null) clearTimeout(poll)
      poll = null
      if (!on) return
      refreshDevices()
      watchDevices()
    },
  }
}

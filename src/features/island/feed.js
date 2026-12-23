// The island's light view of the chats: the daemon's list, read again when the
// workspace stream says something changed, at most once a second. The island
// never mounts the console's state.

import { foldEvents, chatFromSession } from '../../state/reducer.js'
import { signalRows } from '../notify/signals.js'
import { OUTSIDE_LIMIT, isOutside, outsideKey, outsideRows } from './outside.js'
import { createSlotTracker } from './slots.js'

export const MIN_GAP_MS = 1000
export const RETRY_MS = 3000
export const DEVICES_MS = 30_000
/** A streaming reply is many events; the card is drawn again at most this often. */
export const TURN_GAP_MS = 250

const waitsOnYou = (row) => Boolean(row.attention)
const isWorking = (row) => !waitsOnYou(row) && (row.status === 'working' || row.status === 'starting')

/** Waiting chats first, oldest first, then working ones, newest first. */
export function summarize(rows) {
  const here = rows.filter((row) => !row.archived && !row.offline && (waitsOnYou(row) || !row.child))
  const waiting = here.filter(waitsOnYou).sort((a, b) => (a.attention.since ?? 0) - (b.attention.since ?? 0))
  const working = here.filter(isWorking).sort((a, b) => b.updatedAt - a.updatedAt)
  return {
    chats: here,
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
  onBots = () => {},
  onUsage = () => {},
  onTurn = () => {},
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
  let last = { connected: false, chats: [], rows: [], waiting: 0, working: 0 }
  const tracker = createSlotTracker({ now: () => now() })
  let marks = null
  let usageEvery = 0
  let usageAt = -Infinity
  let usageTimer = null
  let watched = null
  let outside = []
  let outsideStop = null
  let outsideTimer = null
  let outsideAt = -Infinity
  let outsideBusy = false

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

  async function readBots() {
    const run = epoch
    try {
      const res = await api?.call('GET', '/bots')
      const list = Array.isArray(res?.bots) ? res.bots : Array.isArray(res) ? res : []
      if (run === epoch) onBots(list.map((bot) => bot.config ?? bot))
    } catch {
      // A Bot's chat still shows, under its id.
    }
  }

  async function readUsage() {
    if (usageTimer !== null) clearTimeout(usageTimer)
    usageTimer = null
    if (!usageEvery || !api) return
    const run = epoch
    // A reading still fresh enough waits out its time.
    const wait = usageAt + usageEvery * 1000 - now()
    if (wait <= 0) {
      usageAt = now()
      try {
        const res = await api.call('GET', '/app-usage')
        if (run === epoch && usageEvery) onUsage(res?.accounts ?? [])
      } catch {
        // Unknown limits show the time.
      }
    }
    if (run !== epoch || !usageEvery) return
    if (usageTimer !== null) clearTimeout(usageTimer)
    usageTimer = setTimeout(readUsage, wait > 0 ? wait : usageEvery * 1000)
  }

  // Chats in other Apps, from the logs the person let RMA show. A daemon
  // without them, or a refusal, leaves the island with its own.
  function listenOutside() {
    if (!api?.nativeChatStream) return
    const run = epoch
    outsideStop = api.nativeChatStream({
      onRevision: () => { if (run === epoch) requestOutside() },
      onClose: (error) => {
        if (run !== epoch) return
        outsideStop = null
        if (error?.status === 404 || error?.status === 405) return
        if (outsideTimer !== null) clearTimeout(outsideTimer)
        outsideTimer = setTimeout(() => {
          outsideTimer = null
          listenOutside()
        }, RETRY_MS)
      },
    })
  }

  function requestOutside() {
    if (outsideBusy || outsideTimer !== null) return
    outsideTimer = setTimeout(readOutside, Math.max(0, outsideAt + MIN_GAP_MS - now()))
  }

  async function readOutside() {
    outsideTimer = null
    if (!api) return
    const run = epoch
    outsideBusy = true
    outsideAt = now()
    try {
      const page = await api.nativeChats({ limit: OUTSIDE_LIMIT })
      if (run !== epoch) return
      outside = page?.rows ?? []
      // Until the island's own chats are read there is nothing to add them to.
      if (last.connected) show()
      watched?.reread?.()
    } catch {
      // The next change asks again.
    } finally {
      if (run === epoch) outsideBusy = false
    }
  }

  // Such a chat is a log, read again when the log grows.
  function followOutside(chatId) {
    const entry = { id: chatId, stop: null, drawn: null, retry: null, reread: null }
    watched = entry
    let reading = false
    let more = false
    entry.reread = async () => {
      if (reading) {
        more = true
        return
      }
      reading = true
      try {
        const page = await api?.nativeChatHistory(outsideKey(chatId))
        if (watched === entry && page) onTurn({ chatId, items: page.items ?? [] })
      } catch {
        // The card keeps what it had.
      }
      reading = false
      if (more && watched === entry) {
        more = false
        entry.reread()
      }
    }
    entry.reread()
  }

  // The focused chat's own events, only while the open island draws them.
  function follow(chatId) {
    if (isOutside({ id: chatId })) return followOutside(chatId)
    const entry = { id: chatId, stop: null, drawn: null, retry: null }
    watched = entry
    const session = sessions.find((s) => s.id === chatId)
    const chat = chatFromSession({ ...(session ?? { id: chatId }), events: [] })
    let cursor = null
    const draw = () => {
      entry.drawn ??= setTimeout(() => {
        entry.drawn = null
        if (watched === entry) onTurn({ chatId, chat })
      }, TURN_GAP_MS)
    }
    const read = () => {
      if (watched !== entry || !api) return
      entry.stop = api.events(chatId, {
        after: cursor,
        onEvent: (event) => {
          if (watched !== entry) return
          foldEvents(chat, [event])
          if (event.seq != null) cursor = event.seq
          draw()
        },
        onClose: (at, error) => {
          cursor = at ?? cursor
          if (watched !== entry || error?.status === 404) return
          entry.retry = setTimeout(read, RETRY_MS)
        },
      })
    }
    read()
  }

  function unfollow() {
    if (!watched) return
    watched.stop?.()
    for (const timer of [watched.drawn, watched.retry]) if (timer !== null) clearTimeout(timer)
    watched = null
  }

  function show() {
    const summary = summarize([
      ...signalRows({ sessions, chats: {}, archived: archived(), devices, thisDevice }),
      ...outsideRows(outside, now()),
    ])
    const bots = new Map(sessions.map((s) => [s.id, s]))
    summary.chats = tracker.observe(summary.chats.map((row) => ({
      ...row,
      botId: bots.get(row.id)?.bot_id ?? null,
      executor: bots.get(row.id)?.executor ?? null,
      // Named only for a chat that runs on another Machine.
      machine: devices?.find((d) => d.id === bots.get(row.id)?.executor && d.id !== thisDevice)?.name ?? null,
    })))
    const ids = new Set(summary.rows.map((row) => `${row.id}:${row.waiting}`))
    const fresh = seen && [...ids].some((id) => !seen.has(id))
    seen = ids
    publish({ connected: true, sessions, ...summary })
    if (fresh) onWork()
    expireMarks()
  }

  // A finished mark goes by itself, so the list is drawn again when it does.
  function expireMarks() {
    if (marks !== null) clearTimeout(marks)
    const wait = tracker.expiresIn()
    marks = wait === null ? null : setTimeout(() => {
      marks = null
      if (api) show()
    }, wait)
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
    unfollow()
    if (usageTimer !== null) clearTimeout(usageTimer)
    usageTimer = null
    if (marks !== null) clearTimeout(marks)
    marks = null
    stop?.()
    stop = null
    outsideStop?.()
    outsideStop = null
    if (outsideTimer !== null) clearTimeout(outsideTimer)
    outsideTimer = null
    outsideBusy = false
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
    listenOutside()
    readBots()
    readUsage()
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
      if (!on) {
        unfollow()
        return
      }
      readBots()
      refreshDevices()
      watchDevices()
    },
    /** Limits are read only while something shows them. */
    setUsage(seconds) {
      if (seconds === usageEvery) return
      usageEvery = seconds
      readUsage()
    },
    watchChat(chatId) {
      if ((watched?.id ?? null) === chatId) return
      unfollow()
      if (chatId) follow(chatId)
    },
    /** A finished or failed chat was looked at: its badge goes. */
    seen(chatId) {
      tracker.seen(chatId)
      publish({ ...last, chats: last.chats.map((c) => (c.id === chatId ? { ...c, badge: null } : c)) })
    },
    cloud: async () => (await api?.cloud()) ?? null,
    api: () => api,
    decisions: async (chatId) => (await api?.decisions(chatId)) ?? [],
    answer: async (decisionId, response) => {
      if (!api) throw new Error('The app is not connected yet.')
      await api.answer(decisionId, response)
      request()
    },
  }
}

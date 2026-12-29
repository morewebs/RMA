// Messages written to a chat whose machine is away. Each waits here until the
// machine is back, then goes out once, in the order it was written. They last
// through closing RMA (in a browser, as long as the tab), and leave on
// sign-out. A message carries the same request id until its machine refuses it,
// so the chat gets it once however often the answer is lost and however many
// windows send it.

import { newRequestId } from './api/daemon.js'
import { canTryAgain, sendProblem } from './send-problem.js'

const KEY = 'openremote-waiting-messages'
const NONE = Object.freeze([])
const word = (value) => typeof value === 'string' && value !== ''

// The machine itself said no. It keeps that answer under the request's id, so
// another try needs a new one. 404 and 503 never reached it.
const refused = (err) => !err?.requestId && err?.status !== 404 && err?.status !== 503

/** Whether the chat shows a message already, though no answer said so yet. */
export function shownIn(row, { timeline = [], queue = [] } = {}) {
  if (!row.tried) return false
  const same = (text) => String(text ?? '').trim() === row.text.trim()
  const last = timeline.findLast((item) => item.kind === 'message' && item.role === 'user')
  return queue.some((item) => same(item.text)) || same(last?.text)
}

/** How long to leave a machine that just came back before asking again. */
export const RETRY_MS = [2000, 5000, 15_000, 30_000]

const readRows = (raw) => {
  try {
    const rows = JSON.parse(raw)
    return Array.isArray(rows)
      ? rows.filter((row) => word(row?.id) && word(row.chat) && word(row.account) && typeof row.text === 'string' && typeof row.words === 'string')
      : NONE
  } catch { return NONE }
}

export function createWaitingMessages({ storage, newId = newRequestId, now = Date.now, watch = null }) {
  const listeners = new Set()
  let memory = ''
  let last = { raw: null, rows: NONE, by: new Map() }
  let chats = new Set()
  const raw = () => {
    try { return storage().getItem(KEY) ?? '' } catch { return memory }
  }
  const view = () => {
    const text = raw()
    if (last.raw !== text) last = { raw: text, rows: text ? readRows(text) : NONE, by: new Map() }
    return last
  }
  const tell = () => { for (const listener of listeners) listener() }
  const save = (rows) => {
    memory = rows.length ? JSON.stringify(rows) : ''
    try {
      if (memory) storage().setItem(KEY, memory)
      else storage().removeItem(KEY)
    } catch { /* Kept in memory. */ }
    tell()
  }
  watch?.((key) => { if (key === KEY || key == null) tell() })

  return {
    /** Every message that waits, oldest first. The same list until one changes. */
    all: () => view().rows,
    /** The ones of one chat in one account. */
    of(chat, account) {
      const { rows, by } = view()
      const key = JSON.stringify([chat, account])
      if (!by.has(key)) {
        const own = rows.filter((row) => row.chat === chat && row.account === account)
        by.set(key, own.length ? own : NONE)
      }
      return by.get(key)
    },
    /** The chats that hold one. The same set until that changes. */
    chats() {
      const next = new Set(view().rows.map((row) => row.chat))
      if (next.size !== chats.size || [...next].some((id) => !chats.has(id))) chats = next
      return chats
    },
    /**
     * `words` is what was typed, `text` what goes out. `tried` says it may be in
     * the chat already: it went out and no answer came. `before` is the message
     * it goes ahead of; without one, or once that one has gone, it goes last.
     */
    hold({ chat, account, words, text, pointed = [], before = null }) {
      const id = newId()
      const row = { id, request: id, chat, account, words, text, pointed, at: now(), tried: false, why: null, again: false }
      const { rows } = view()
      const at = rows.findIndex((each) => each.id === before && each.chat === chat)
      save(at < 0 ? [...rows, row] : rows.toSpliced(at, 0, row))
      return row
    },
    note(id, change) {
      if (view().rows.some((row) => row.id === id)) save(view().rows.map((row) => (row.id === id ? { ...row, ...change } : row)))
    },
    /** Its machine refused it as `request`. Another window may have heard so first. */
    refused(id, request) {
      if (view().rows.some((row) => row.id === id && row.request === request)) this.note(id, { request: newId(), tried: false })
    },
    drop: (id) => save(view().rows.filter((row) => row.id !== id)),
    /** `chats` is a set of chat ids that were deleted. */
    dropChats(chats) {
      if (view().rows.some((row) => chats.has(row.chat))) save(view().rows.filter((row) => !chats.has(row.chat)))
    },
    forget: () => { if (view().rows.length) save([]) },
    subscribe(listener) {
      listeners.add(listener)
      return () => listeners.delete(listener)
    },
  }
}

/**
 * Sends what waits, one message of a chat at a time. `reach(row)` says whether
 * the chat's machine can take it now, `ready(row)` gets the chat ready for it,
 * `deliver(row)` sends it, and `failed(row, why)` hears of one that will not go.
 * Call `run` whenever any of them may have changed.
 */
export function createWaitingSender({ waiting, later = setTimeout, stop = clearTimeout }) {
  const busy = new Set()
  const tries = new Map()
  const timers = new Map()
  let latest = null

  const go = async (row) => {
    busy.add(row.chat)
    let went = false
    try {
      if (latest.ready) await latest.ready(row)
      // The page left, or the person took the message back.
      if (latest && waiting.all().some(({ id }) => id === row.id)) {
        went = true
        waiting.note(row.id, { tried: true })
        await latest.deliver(row)
        waiting.drop(row.id)
      }
      tries.delete(row.id)
    } catch (err) {
      if (went && refused(err)) waiting.refused(row.id, row.request)
      else if (went && !err?.requestId) waiting.note(row.id, { tried: row.tried })
      // The page left: the message waits for the next one.
      if (!latest) return
      const tried = tries.get(row.id) ?? 0
      const there = latest.reach(row)
      if (canTryAgain(err) && (!there || tried < RETRY_MS.length)) {
        // The machine left again, or is still on its way up.
        if (there) {
          tries.set(row.id, tried + 1)
          timers.set(row.chat, later(() => { timers.delete(row.chat); run() }, RETRY_MS[tried]))
        }
      } else {
        tries.delete(row.id)
        const why = sendProblem(err)
        waiting.note(row.id, { why, again: canTryAgain(err) })
        latest.failed?.(row, why)
      }
    } finally {
      busy.delete(row.chat)
    }
    run()
  }

  // The first message of each chat. One that failed holds back the rest: they
  // may only make sense after it.
  function run(next = latest) {
    latest = next
    if (!latest) return
    const seen = new Set()
    for (const row of waiting.all()) {
      if (seen.has(row.chat)) continue
      seen.add(row.chat)
      if (row.why || busy.has(row.chat) || timers.has(row.chat) || !latest.reach(row)) continue
      void go(row)
    }
  }
  return {
    run,
    /** Stop asking: the page is leaving. */
    end() {
      latest = null
      for (const timer of timers.values()) stop(timer)
      timers.clear()
    },
  }
}

export const waitingMessages = createWaitingMessages({
  // A browser can be anyone's: there they last as long as the tab.
  storage: () => (globalThis.window?.__OPENREMOTE_WEB__ ? sessionStorage : localStorage),
  watch: typeof window === 'undefined' ? null : (tell) => window.addEventListener('storage', (event) => tell(event.key)),
})

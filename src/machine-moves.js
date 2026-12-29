// Moving a chat to another of the person's machines: which machines it can go
// to, what the move says before and while it happens, and the moves under way.
// The machine a chat is on does the work, so a move goes on with every window
// closed. This only asks how far it is. Pure apart from what is handed in.

import { isPhone, signedIn } from './cloud.js'
import { errorCopy } from './error-copy.js'
import { sizeWord } from './features/files/rows.js'
import { isBrowser, machineName } from './machines/machine-line.js'
import { list } from './shape.js'
import { isNativeChatId } from './state/native-chats.js'

const KEPT = 'rma-moving-chats'
const LAST = 'rma-move-machine'
const POLL_MS = 1000
const AWAY_MS = 4000

/** Where a chat on `from` (null: this computer) can go: this computer first, then by name. */
export function machinesFor(devices, { from = null, thisDevice = null } = {}) {
  const here = (device) => device.id === thisDevice
  return list(devices)
    .filter((device) => device.id !== (from ?? thisDevice) && !isPhone(device) && !isBrowser(device) && (device.kind === 'machine' || here(device)))
    .map((device) => ({
      id: device.id, name: here(device) ? 'this computer' : machineName(device), platform: device.platform,
      here: here(device), online: here(device) || Boolean(device.online), keyChanged: device.problem === 'key_changed',
    }))
    .sort((a, b) => Number(b.here) - Number(a.here) || a.name.localeCompare(b.name))
}

/** Whether a chat is one that can leave its machine at all. What passes by itself is said in the window. */
export function mayLeave(chat, { access, cloud, machines }) {
  if (!signedIn(cloud) || (access !== 'here' && access !== 'remote')) return false
  if (chat.parent || chat.botId || chat.shared || chat.movedTo || isNativeChatId(chat.id)) return false
  return machines.length > 0
}

export function lastMachine(storage = globalThis.localStorage) {
  try {
    return storage?.getItem(LAST) ?? null
  } catch {
    return null
  }
}
export function keepMachine(id, storage = globalThis.localStorage) {
  try {
    storage?.setItem(LAST, id)
  } catch {
    /* It holds for this window. */
  }
}

/** The machine chosen last if it can be reached, else the first that can. */
export const firstChoice = (machines, last) =>
  (machines.find((one) => one.id === last && one.online && !one.keyChanged) ?? machines.find((one) => one.online && !one.keyChanged))?.id ?? null

const count = (n, one, many) => `${n} ${n === 1 ? one : many}`
const starts = (words) => words.charAt(0).toUpperCase() + words.slice(1)
/** A machine's name as a sentence begins with it: only "this computer" takes a capital. */
export const opening = (name) => (name === 'this computer' ? 'This computer' : name)

/**
 * What the machine answered, as `{ label, before, path, text, tone }` lines in
 * the order they matter. `path` is a folder there, or names here.
 */
export function lookLines({ signed_in: signedInThere, lands, load, commits = 0, private: isPrivate = false }, { app }) {
  const lines = []
  const unsaved = (load?.changed ?? 0) + (load?.new ?? 0) > 0
  if (lands) {
    lines.push({
      label: 'Works in',
      before: lands.how === 'worktree' ? 'A worktree of ' : null,
      path: lands.folder,
      text: lands.how === 'new' ? 'a new folder' : lands.how === 'worktree' ? 'which stays as it is' : unsaved ? 'where your unsaved changes are added' : null,
    })
  }
  const goes = [
    'the conversation',
    commits > 0 && count(commits, 'commit', 'commits'),
    load?.changed > 0 && count(load.changed, 'changed file', 'changed files'),
    load?.new > 0 && count(load.new, 'new file', 'new files'),
  ].filter(Boolean)
  const heavy = load?.bytes >= 1024 * 1024 ? `, ${sizeWord(load.bytes)}` : ''
  lines.push({ label: 'Goes along', text: `${starts(goes.length > 1 ? `${goes.slice(0, -1).join(', ')} and ${goes.at(-1)}` : goes[0])}${heavy}` })
  const total = load?.stays_total ?? 0
  if (total > 0) {
    const named = list(load.stays).slice(0, 3).map((path) => String(path).replace(/[\\/]+$/, ''))
    const more = total - named.length
    lines.push({ label: 'Stays', path: named.join(', '), text: `${more > 0 ? `and ${more} more, ` : ''}ignored by Git` })
  }
  const own = list(load?.own_git)
  if (own.length) lines.push({ label: total > 0 ? '' : 'Stays', path: own.slice(0, 3).join(', '), text: `${own.length > 3 ? `and ${own.length - 3} more, ` : ''}with Git history of ${own.length === 1 ? 'its' : 'their'} own` })
  if (isPrivate) lines.push({ label: 'Seen by', text: 'All your devices from then on. Now only this computer has the chat.' })
  if (!signedInThere) lines.push({ label: 'Sign-in', text: `${app} is not signed in there. You can sign in after the move.`, tone: 'attention' })
  return lines
}

const OLD_ROUTE = /not available to your other devices/i

/**
 * Why a chat does not move, as `{ text, machine, action }`: `machine` is the
 * one Machines can help with. `to` and `from` are `{ id, name }`.
 */
export function moveTrouble(error, { to, from, app }) {
  const code = error?.code
  const status = error?.status
  const said = error?.message ?? ''
  if (code === 'offline') {
    return /^this computer is not connected/i.test(said)
      ? { text: `${opening(from.name)} is not connected to your other machines right now.` }
      : { text: `${opening(to.name)} does not answer. The chat stays as it is until it does.` }
  }
  if (code === 'too-old') return { text: `${opening(to.name)} needs a newer RMA first.`, machine: to.id, action: 'Update it in Machines' }
  if (code === 'no-app') return { text: `${app} is not installed on ${to.name}.`, machine: to.id, action: 'Install it in Machines' }
  if (code === 'refused') return { text: `${opening(to.name)} does not run chats for your other devices.`, machine: to.id, action: 'Look at it in Machines' }
  if (code && typeof status === 'number' && status > 0) return { text: starts(said) }
  // An RMA without these routes answers with no code.
  if (status === 404 || status === 405 || OLD_ROUTE.test(said)) return { text: `${opening(from.name)} needs a newer RMA first.`, machine: from.id, action: 'Update it in Machines' }
  if ([502, 503, 504].includes(status)) return { text: `${opening(from.name)} does not answer.` }
  return { text: errorCopy(error) }
}

/** One line on how far a move is. */
export function moveWords({ step, sent = 0, total = 0, away = false, unsure = false }, { to, from }) {
  if (unsure) return `It may be on ${to} already. Waiting for ${to} to answer`
  if (away) return `Waiting for ${from} to answer`
  if (step === 'sending') return total > 0 ? `Sending ${sizeWord(Math.min(sent, total))} of ${sizeWord(total)}` : 'Sending'
  if (step === 'opening') return `Opening it on ${to}`
  return 'Packing the chat and its project'
}

/** How much of a move is done, 0 to 1. Packing and opening take no part of the way. */
export const moveShare = ({ step, sent = 0, total = 0 }) =>
  (step === 'opening' || step === 'done' ? 1 : step === 'sending' && total > 0 ? Math.min(1, sent / total) : 0)

const isOver = (move) => move.step === 'done' || move.step === 'failed'
const route = (chat) => `/sessions/${encodeURIComponent(chat)}/move`

/**
 * The moves this console follows. One is `{ chat, title, harness, from, to, name,
 * step, sent, total, there, error, code, away, unsure }`: `from` is the device the chat is on
 * (null: this computer), `there` the new chat. `connect` hands over the way to
 * the daemons: `call(device, method, path, body)`, `ended(move, seen)`, where
 * `seen` says that a window follows the move and shows its end itself, and
 * `letIn(move, what)`, which tells this computer what it may let in.
 */
export function createMoves({ storage = globalThis.localStorage, later = setTimeout, cancel = clearTimeout } = {}) {
  let moves = new Map()
  let ways = null
  const timers = new Map()
  const asking = new Set()
  const watched = new Map()
  const listeners = new Set()

  const kept = () => {
    try {
      const rows = JSON.parse(storage?.getItem(KEPT) ?? '[]')
      return Array.isArray(rows) ? rows.filter((row) => typeof row?.chat === 'string' && typeof row.to === 'string') : []
    } catch {
      return []
    }
  }
  // Every window writes only about the move it knows more of.
  const keep = (chat) => {
    try {
      const move = moves.get(chat)
      const rows = kept().filter((row) => row.chat !== chat)
      if (move && !isOver(move)) {
        const { title, harness, from, to, name, asked } = move
        rows.push({ chat, title, harness, from, to, name, asked })
      }
      if (rows.length) storage?.setItem(KEPT, JSON.stringify(rows))
      else storage?.removeItem(KEPT)
    } catch {
      /* Followed for as long as this window is open. */
    }
  }
  const put = (chat, move) => {
    moves = new Map(moves)
    if (move) moves.set(chat, move)
    else moves.delete(chat)
    keep(chat)
    for (const listener of [...listeners]) listener()
  }
  const change = (chat, news) => {
    const now = moves.get(chat)
    if (now) put(chat, { ...now, ...news })
  }

  const leave = (chat) => {
    cancel(timers.get(chat))
    timers.delete(chat)
    put(chat, null)
  }

  function finish(chat, news) {
    cancel(timers.get(chat))
    timers.delete(chat)
    change(chat, { ...news, away: false })
    const move = moves.get(chat)
    ways?.ended?.(move, watched.has(chat))
    // The chat itself says that it moved. A failure waits to be read.
    if (move.step === 'done' && !watched.has(chat)) put(chat, null)
  }

  /** What the daemon says of a move. Null: there is none, and nobody here waits for one. */
  async function read(move) {
    const { move: now } = await ways.call(move.from, 'GET', route(move.chat))
    if (now && now.machine === move.to) {
      const { step, sent, total, error, code, unsure = false, chat: there = null } = now
      return { step, sent, total, error, code, unsure, there }
    }
    // It was started again meanwhile. Then the chat says how it ended.
    const session = await ways.call(move.from, 'GET', `/sessions/${encodeURIComponent(move.chat)}`)
    if (session?.moved_to?.device === move.to) return { step: 'done', there: session.moved_to.chat }
    if (session?.moving_to?.device === move.to) return { step: session.moving_to.chat ? 'opening' : 'packing', sent: 0, total: 0, unsure: Boolean(session.moving_to.chat) }
    // Somebody else's, called off where it was begun.
    if (!move.asked) return null
    return { step: 'failed', code: 'cut-short', error: 'RMA was restarted during the move, so the chat stayed where it is.' }
  }

  function follow(chat, wait = POLL_MS) {
    cancel(timers.get(chat))
    timers.set(chat, later(async () => {
      const move = moves.get(chat)
      if (!move || isOver(move) || !ways || asking.has(chat)) return
      asking.add(chat)
      let news = null
      let gone = false
      try {
        news = await read(move)
        gone = !news
      } catch (error) {
        news = error?.status === 404 ? { step: 'failed', code: 'unknown', error: 'This chat is gone.' } : null
      } finally {
        asking.delete(chat)
      }
      // Called off, or begun anew, while the answer was on its way.
      if (!ways || moves.get(chat)?.started !== move.started) return
      if (gone) leave(chat)
      else if (!news) {
        change(chat, { away: true })
        follow(chat, AWAY_MS)
      } else if (isOver(news)) finish(chat, news)
      else {
        const { step, sent, total, unsure } = news
        change(chat, { step, sent, total, unsure, away: false })
        follow(chat)
      }
    }, wait))
  }

  const taken = (row) => ({ ...row, step: 'packing', sent: 0, total: 0, away: false, unsure: false, started: Symbol('move') })

  return {
    connect(next) {
      ways = next
      for (const row of kept()) {
        if (moves.has(row.chat)) continue
        put(row.chat, taken(row))
        // This computer forgets what it lets in when RMA restarts.
        if (row.asked) void ways.letIn?.(row, 'move')
      }
      for (const move of moves.values()) if (!isOver(move)) follow(move.chat, 0)
      return () => { if (ways === next) ways = null }
    },

    /** Begins a move. Refused, it throws and nothing is followed. */
    async start({ chat, title, harness = null, from = null, to, name }) {
      const row = { chat, title, harness, from, to, name, asked: true }
      await ways.letIn?.(row, 'move')
      const begun = await ways.call(from, 'POST', route(chat), { machine: to })
      if (begun?.machine !== to) throw Object.assign(new Error('This chat is moving to another machine already.'), { status: 409, code: 'not-now' })
      put(chat, { ...taken(row), step: begun.step, sent: begun.sent, total: begun.total })
      follow(chat)
    },

    /** Follows a move that another window or device began. */
    adopt(row) {
      const known = moves.get(row.chat)
      if (known && (!isOver(known) || known.to !== row.to)) return
      put(row.chat, taken(row))
      if (ways) follow(row.chat, 0)
    },

    /** Stops a move that has not arrived. Too late, it throws and the move goes on. */
    async callOff(chat) {
      const move = moves.get(chat)
      if (!move) return null
      try {
        const session = await ways.call(move.from, 'DELETE', route(chat))
        leave(chat)
        return session
      } catch (error) {
        if (error?.code !== 'arrived') throw error
        const news = await read(move)
        if (news && isOver(news)) finish(chat, news)
        return null
      }
    },

    /** Goes on with the chat where it is, whatever became of the move. */
    async stay(chat, from) {
      const session = await ways.call(from, 'POST', `${route(chat)}/stay`, {})
      leave(chat)
      return session
    },

    /** A failure that was read. */
    forget(chat) {
      const move = moves.get(chat)
      if (move && isOver(move)) put(chat, null)
    },

    /** A window that shows how a move ends. Answers the way to leave it. */
    watch(chat) {
      watched.set(chat, (watched.get(chat) ?? 0) + 1)
      return () => {
        const left = watched.get(chat) - 1
        if (left > 0) return
        watched.delete(chat)
        if (moves.get(chat)?.step === 'done') put(chat, null)
      }
    },

    read: () => moves,
    subscribe(listener) {
      listeners.add(listener)
      return () => listeners.delete(listener)
    },
  }
}

export const chatMoves = createMoves()

/** The one window that moves a chat, opened from any menu. `read` is its chat, or null. */
export const moveWindow = (() => {
  let chat = null
  const listeners = new Set()
  return {
    ask(next) {
      chat = next
      for (const listener of [...listeners]) listener()
    },
    read: () => chat,
    subscribe(listener) {
      listeners.add(listener)
      return () => listeners.delete(listener)
    },
  }
})()

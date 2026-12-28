// A teammate's chat, read live from the computer that runs it. `ask(question,
// signal)` puts one sealed question to that computer and answers what it said;
// how it gets there is the host's business (this computer's daemon, or the
// page itself on the web).

import { relativeTime } from '../relative-time.js'
import { needsUpdate } from '../cloud-teams.js'
import { chatFromSession, foldEvents } from './reducer.js'
import { mergeEvents } from './outside-chat.js'

export const sharedChatId = (share) => 'shared-' + share

/** What a team shares, busy ones first, then the latest to have moved. */
export function sharesAnswer(payload) {
  if (!Array.isArray(payload?.shares)) throw new Error('The list of shared chats is incomplete.')
  const rows = payload.shares.filter((row) => row && typeof row.id === 'string' && typeof row.key === 'string')
  const busy = (row) => Number(Boolean(row.online && row.working))
  return rows.sort((a, b) => busy(b) - busy(a) || (b.active_at ?? 0) - (a.active_at ?? 0) || a.id.localeCompare(b.id))
}

/** Where a shared chat stands, in a few words. */
export function shareState(row, now = Date.now()) {
  if (!row.online) return 'Computer offline'
  if (row.working) return 'Working'
  return row.active_at > 0 ? `Active ${relativeTime(row.active_at * 1000, now)}` : ''
}

export const shareOwner = (row) => (row.mine ? 'You' : row.email)

const OVER = new Set(['share_not_found', 'team_not_found', 'forbidden'])

/**
 * What a failed question means: `over` when asking again cannot help, and the
 * words for it. `who` is the person whose computer runs the chat.
 */
export function readProblem(error, who) {
  const code = error?.code
  if (OVER.has(code)) return { over: true, words: 'This chat is not shared with you any more.' }
  if (code === 'share_offline') {
    return { over: false, words: `${who === 'You' ? 'Your' : `${who}’s`} computer is offline. This chat opens when it is back.`, offline: true }
  }
  if (code === 'signed_out' || error?.status === 401) return { over: true, words: 'Sign in again to read this chat.' }
  if (needsUpdate(error)) return { over: true, words: 'Update RMA on this device to read shared chats.' }
  return { over: false, words: 'Reconnecting to this chat.' }
}

const pause = (ms, signal) => new Promise((done) => {
  if (signal.aborted) return done()
  const timer = setTimeout(end, ms)
  function end() {
    clearTimeout(timer)
    signal.removeEventListener('abort', end)
    done()
  }
  signal.addEventListener('abort', end)
  return undefined
})

/** How long to leave a computer alone after the `tries`-th failure in a row. */
export const readAgainIn = (tries) => Math.min(15_000, 1000 * 2 ** Math.min(tries, 4))

/**
 * Reads the chat's newest part, then everything that comes after it, until
 * `signal` stops it. Each answer goes to `onPage(page, first)`; a failure goes
 * to `onProblem(problem)`, and what was read stays.
 */
export async function followShared(ask, { who, signal, onPage, onProblem, ready = async () => {}, rest = pause }) {
  let next = null
  let working = null
  let tries = 0
  while (!signal.aborted) {
    await ready()
    if (signal.aborted) return
    try {
      const page = await ask(next == null ? { q: 'read' } : { q: 'read', from: next, wait: true, working }, signal)
      if (signal.aborted) return
      const first = next == null
      next = page.next
      working = page.working
      tries = 0
      onPage(page, first)
    } catch (error) {
      if (signal.aborted) return
      const problem = readProblem(error, who)
      onProblem(problem)
      if (problem.over) return
      await rest(readAgainIn(tries), signal)
      tries += 1
    }
  }
}

/** Every event from the start: what is on hand, and the older pages before it. */
export async function wholeShared(ask, { events, before }, signal) {
  let all = events
  let at = before
  while (at != null) {
    const page = await ask({ q: 'read', before: at }, signal)
    all = mergeEvents(page.events ?? [], all)
    // An answer that is no older would go round for ever.
    at = page.before != null && page.before < at ? page.before : null
  }
  return all
}

/** What the new chat starts with: who said what, and nothing of the steps. */
export const saidInShared = (events) => events
  .filter((event) => event.type === 'message.added' && event.message.text?.trim())
  .map(({ message }) => ({ role: message.role, text: message.text }))

/** The largest chat to carry on with, a little under what the computer takes. */
const MOST = 3_500_000

/** The newest messages that fit. */
export function newestThatFit(messages, most = MOST) {
  let size = 0
  let from = messages.length
  while (from > 0) {
    size += JSON.stringify(messages[from - 1]).length * 1.5
    if (size > most) break
    from -= 1
  }
  return messages.slice(from)
}

/** The share and what was read of it as one chat. `live` is null until the first page is in. */
export function sharedChat(row, live) {
  const chat = chatFromSession({
    id: sharedChatId(row.id), harness: live?.app ?? row.app, title: live?.title ?? row.title, workspace: null,
    status: live?.working ? 'running' : 'idle', updated_at: (row.active_at ?? 0) * 1000,
  })
  chat.shared = true
  if (!live) return chat
  // A step that began on an older page is drawn once that page is here.
  const begun = new Set()
  foldEvents(chat, live.events.filter((event) => {
    if (event.type === 'tool.started') begun.add(event.call_id)
    return event.type !== 'tool.result' || begun.has(event.call_id)
  }))
  chat.foldedSeq ??= 0
  chat.title = live.title ?? row.title
  chat.status = live.working ? 'running' : 'idle'
  return chat
}

const bytesOf = (text) => Uint8Array.from(atob(text), (letter) => letter.charCodeAt(0))

/** A picture of one of the messages, which comes in parts. */
export async function sharedPicture(ask, blob, signal) {
  const parts = []
  let have = 0
  for (;;) {
    const part = await ask({ q: 'picture', blob, offset: have }, signal)
    const bytes = bytesOf(part.data)
    parts.push(bytes)
    have += bytes.length
    if (have >= part.size || !bytes.length) return new Blob(parts, { type: part.mime })
  }
}

/**
 * The daemon's API for the parts of ChatView that ask about the chat by its
 * id. The chat is on somebody else's computer: there is nothing here to read
 * but its pictures, and nothing to change.
 */
export function sharedApi(api, chatId, picture) {
  const own = Object.create(api)
  own.call = (method, path, ...rest) => path.includes(chatId)
    ? Promise.reject(Object.assign(new Error('This chat is on a teammate’s computer.'), { status: 404 }))
    : api.call(method, path, ...rest)
  own.blob = picture
  return own
}

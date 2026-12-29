// A teammate's chat, read live from the computer that runs it. `ask(question,
// signal)` puts one sealed question to that computer and answers what it said;
// how it gets there is the host's business (this computer's daemon, or the
// page itself on the web).

import { relativeTime } from '../relative-time.js'
import { needsUpdate } from '../cloud-teams.js'
import { handWords } from '../share-chat.js'
import { chatFromSession, foldEvents, retireLiveItems } from './reducer.js'
import { mergeEvents } from './outside-chat.js'
import { STILL_WORKING } from '../error-copy.js'
import { STATUSES } from '../status-words.js'

const text = (value, most = Infinity) => (typeof value === 'string' ? value.slice(0, most) : '')
const count = (value) => (Number.isSafeInteger(value) && value >= 0 ? value : null)

export const sharedChatId = (share) => 'shared-' + share

/** What a team shares: the ones handed to you first, then the busy ones, then the latest to have moved. */
export function sharesAnswer(payload) {
  if (!Array.isArray(payload?.shares)) throw new Error('The list of shared chats is incomplete.')
  const rows = payload.shares.filter((row) => row && typeof row.id === 'string' && typeof row.key === 'string')
    .map((row) => ({ ...row, title: text(row.title) || 'New chat', app: text(row.app), email: text(row.email) || 'A teammate' }))
  const busy = (row) => Number(Boolean(row.online && row.working))
  const yours = (row) => (canReply(row) ? 1 + Number(needsAnswer(row)) : 0)
  return rows.sort((a, b) => yours(b) - yours(a) || busy(b) - busy(a) || (b.active_at ?? 0) - (a.active_at ?? 0) || a.id.localeCompare(b.id))
}

/** Whether the chat is handed to this person. */
export const canReply = (row) => row.can_reply === true && !row.mine
/** Whether its App waits for an answer this person may give. */
export const needsAnswer = (row) => Boolean(row.online && row.waiting && canReply(row))

/** Who a chat of your own is handed to, in a few words, or null. */
export const handedTo = (row) => (Array.isArray(row.hands) && row.hands.length ? handWords(row.hands) : null)

/** Where a shared chat stands, in a few words. */
export function shareState(row, now = Date.now()) {
  if (!row.online) return 'Computer offline'
  if (needsAnswer(row)) return 'Needs an answer'
  if (row.working) return 'Working'
  if (canReply(row)) return 'You can reply'
  return row.active_at > 0 ? `Active ${relativeTime(row.active_at * 1000, now)}` : ''
}

export const shareOwner = (row) => (row.mine ? 'You' : row.email)

const PICTURES = new Set(['image/png', 'image/jpeg', 'image/gif', 'image/webp'])

function pictures(list, extra = () => ({})) {
  if (!Array.isArray(list)) return undefined
  const known = list.slice(0, 50).filter((one) => /^[0-9a-f]{64}$/.test(one?.blob) && PICTURES.has(one.mime))
  return known.length ? known.map((one) => ({ blob: one.blob, mime: one.mime, ...extra(one) })) : undefined
}

// What a shared chat is made of. Another person's computer sent it, so each
// part is taken by name and by kind, and everything else is left out: nothing
// in it can ask for an answer or break the page.
const PARTS = {
  'turn.started': () => ({}),
  'turn.completed': (event) => ({ coarse: text(event.coarse, 40) }),
  'message.delta': (event) => ({ text: text(event.text) }),
  'tool.started': (event) => ({ name: text(event.name, 80), call_id: text(event.call_id, 40), input: {} }),
  'tool.result': (event) => ({ name: text(event.name, 80), call_id: text(event.call_id, 40), is_error: event.is_error === true, output: '' }),
  'message.added': ({ seq, message }) => {
    if (message?.role !== 'user' && message?.role !== 'assistant') return null
    const said = { id: 'm' + seq, turn: count(message.turn) ?? 0, role: message.role, text: text(message.text) }
    const images = pictures(message.images)
    const media = pictures(message.media, (one) => ({ name: text(one.name, 300), size: count(one.size) ?? 0, source: text(one.source, 2000) }))
    if (images) said.images = images
    if (media) said.media = media
    if (message.origin) {
      said.origin = { kind: 'agent', chat: '', title: text(message.origin.title, 80), report: message.origin.report === true }
    }
    return { message: said }
  },
}

const record = (value) => (value && typeof value === 'object' && !Array.isArray(value) ? value : null)
const line = (value, most) => (typeof value === 'string' && value ? value.slice(0, most) : null)
const originOf = (origin) => (record(origin)
  ? { kind: text(origin.kind, 40) || 'agent', chat: '', title: text(origin.title, 80), report: origin.report === true }
  : null)

const optionOf = (option) => (record(option) && typeof option.id === 'string'
  ? { ...option, label: text(option.label, 2000) || option.id } : null)

// What more there is of a chat for the people it is handed to, who answer for
// its owner: all of the steps, and what the App asks. The same rule holds:
// each part by name.
const HANDED = {
  ...PARTS,
  'message.added': (event) => {
    const part = PARTS['message.added'](event)
    if (!part) return null
    const { by, origin } = event.message
    const { origin: _team, ...said } = part.message
    return { message: { ...said, ...(record(origin) ? { origin: originOf(origin) } : {}), ...(line(by, 320) ? { by: line(by, 320) } : {}) } }
  },
  'tool.started': (event) => ({
    name: text(event.name, 200), call_id: text(event.call_id, 200), input: event.input ?? {}, parent_call_id: line(event.parent_call_id, 200),
  }),
  'tool.result': (event) => ({
    name: text(event.name, 200), call_id: text(event.call_id, 200), is_error: event.is_error === true,
    output: event.output ?? '', images: pictures(event.images) ?? [], parent_call_id: line(event.parent_call_id, 200),
  }),
  'decision.requested': ({ decision }) => {
    if (typeof decision?.id !== 'string') return null
    return { decision: {
      id: decision.id, turn: count(decision.turn) ?? 0, kind: text(decision.kind, 40), state: text(decision.state, 40),
      tool_name: line(decision.tool_name, 200), harness_request: record(decision.harness_request) ?? {},
      options: (Array.isArray(decision.options) ? decision.options : []).map(optionOf).filter(Boolean), created_at: count(decision.created_at),
    } }
  },
  'decision.responded': (event) => ({ decision_id: text(event.decision_id, 80), choice: line(event.choice, 2000), reply: record(event.reply), by: line(event.by, 320) }),
  'decision.retired': (event) => ({ decision_id: text(event.decision_id, 80), by: text(event.by, 40) }),
  'session.status_changed': (event) => (STATUSES.includes(event.status) ? { status: event.status, reason: line(event.reason, 40_000) } : null),
  'note.added': (event) => ({ text: text(event.text) }),
  'daemon.error': (event) => ({ message: text(event.message) }),
}

/** The word an act has to name and how the chat stands, for the people it is handed to. */
function handedPart(answer) {
  const chat = record(answer.chat)
  if (typeof answer.token !== 'string' || !answer.token || !chat) return null
  return {
    token: answer.token,
    chat: {
      status: STATUSES.includes(chat.status) ? chat.status : 'idle', last_error: line(chat.last_error, 40_000), queue_paused: chat.queue_paused === true,
      queue: (Array.isArray(chat.queue) ? chat.queue : []).filter((item) => typeof item?.id === 'string')
        .map((item) => ({ id: item.id, text: text(item.text), at: count(item.at) ?? 0, by: line(item.by, 320), origin: originOf(item.origin) })),
    },
  }
}

function sharedEvent(event, parts) {
  const seq = count(event?.seq)
  if (seq == null || !Object.hasOwn(parts, event.type)) return null
  const part = parts[event.type](event)
  if (!part) return null
  const at = count(event.at)
  return { type: event.type, seq, ...(at == null ? {} : { at }), ...(event.type === 'message.added' ? {} : { turn: count(event.turn) ?? 0 }), ...part }
}

/** One answer of the computer that runs the chat, or an error when it is none. */
export function sharedPage(answer) {
  const next = count(answer?.next)
  if (next == null || !Array.isArray(answer.events) || typeof answer.part !== 'string') {
    throw new Error('That computer’s answer could not be read.')
  }
  const handed = handedPart(answer)
  const parts = handed ? HANDED : PARTS
  return {
    title: text(answer.title, 300) || 'New chat', app: text(answer.app, 80), working: answer.working === true,
    part: answer.part, before: count(answer.before), next, more: answer.more === true,
    events: answer.events.map((event) => sharedEvent(event, parts)).filter(Boolean),
    handed,
  }
}

const readPage = async (ask, question, signal) => sharedPage(await ask({ q: 'read', ...question }, signal))

/** How much of a chat stays in the window: beyond it no older part is read, and the oldest one goes. */
const MOST_EVENTS = 40_000
const MOST_TEXT = 40_000_000
const size = (value) => (value == null ? 0 : typeof value === 'string' ? value.length : JSON.stringify(value).length)
const weights = new WeakMap()
function weight(event) {
  const known = weights.get(event)
  if (known) return known
  const weighs = size(event.text ?? event.message?.text) + size(event.input) + size(event.output) + size(event.decision) + 100
  weights.set(event, weighs)
  return weighs
}

/** `events` and where the older ones start, within what the window holds. */
export function withinWindow({ events, before }, { mostEvents = MOST_EVENTS, mostText = MOST_TEXT } = {}) {
  let from = events.length
  let taken = 0
  while (from > 0) {
    taken += weight(events[from - 1])
    if (events.length - from >= mostEvents || taken > mostText) break
    from -= 1
  }
  if (from === 0 || from === events.length) return { events, before, full: false }
  return { events: events.slice(from), before: events[from].seq, full: true }
}

/** The chat with one more answer in it. An answer about another reading of it replaces what is here. */
export function withPage(live, page, first) {
  const at = { title: page.title, app: page.app, working: page.working, part: page.part, handed: page.handed ?? null }
  if (first || !live || live.part !== page.part) return { ...at, events: page.events, before: page.before, full: false }
  const kept = withinWindow({ events: mergeEvents(live.events, page.events), before: live.before })
  return { ...at, ...kept, full: live.full || kept.full }
}

/** The part before what is on hand, or null when there is none to add. */
export async function olderPage(ask, live, signal) {
  if (live?.before == null || live.full) return null
  const page = await readPage(ask, { before: live.before, part: live.part }, signal)
  return page.part === live.part ? page : null
}

/** The chat with its next older part. */
export function withOlder(live, page) {
  const before = page.before != null && page.before < live.before ? page.before : null
  const all = mergeEvents(page.events, live.events)
  const kept = withinWindow({ events: all, before })
  // What would push out the newest is not added at all.
  return kept.full ? { ...live, full: true } : { ...live, events: all, before }
}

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

/** The least time between two questions, however fast the answers come. */
const BETWEEN = 400

/**
 * Reads the chat's newest part, then everything that comes after it, until
 * `signal` stops it. Each answer goes to `onPage(page, first)`, and `first` is
 * true again when the chat was rewound; a failure goes to
 * `onProblem(problem)`, and what was read stays.
 */
export async function followShared(ask, { who, signal, onPage, onProblem, ready = async () => {}, rest = pause, now = Date.now }) {
  let next = null
  let part = null
  let working = null
  let tries = 0
  while (!signal.aborted) {
    await ready()
    if (signal.aborted) return
    try {
      const asked = now()
      const page = await readPage(ask, next == null ? {} : { from: next, part, wait: true, working }, signal)
      if (signal.aborted) return
      const first = part !== page.part
      next = page.next
      part = page.part
      working = page.working
      tries = 0
      onPage(page, first)
      const left = BETWEEN - (now() - asked)
      if (left > 0) await rest(left, signal)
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

/** The most older parts one Continue asks for: some 30 MB. */
const MOST_PAGES = 200

const refusal = (code, message, more) => Object.assign(new Error(message), { status: 409, code, ...more })

/** What may still have been done when no clear answer came. */
const unsure = (error) => !(error?.status > 0) || error.status >= 500

/** How often the computer is asked how an act went while it is still at it. */
const MOST_ASKS = 4

/**
 * Does one thing in a chat that is handed to this person. `what` is
 * `{ do, ... }`, `act(question)` brings it to the computer that runs the chat,
 * and `word()` is what that computer gave out last. It gives out a new one
 * when it starts again: then the chat is read with `ask` and the same act goes
 * out once more, under the same id, so it is never done twice.
 */
export async function actOnShared({ ask, act, word }, what, { requestId, rest = (ms) => new Promise((done) => { setTimeout(done, ms) }) }) {
  let token = word()
  let read = false
  for (let asks = 1; ; ) {
    if (!token) throw refusal('cannot_reply', 'This chat is not handed to you any more.')
    let said
    try {
      said = await act({ ...what, token, request_id: requestId })
    } catch (error) {
      // The next try carries the same id.
      if (unsure(error) && error && typeof error === 'object') error.requestId = requestId
      throw error
    }
    if (said?.ok === true) return
    if (said?.code === 'stale' && !read) {
      read = true
      token = (await readPage(ask, {})).handed?.token
      continue
    }
    if (said?.code === 'pending') {
      if (asks >= MOST_ASKS) throw Object.assign(new Error('Still working.'), { code: STILL_WORKING, requestId })
      asks += 1
      await rest(1000)
      continue
    }
    throw refusal(text(said?.code, 40) || 'failed', text(said?.error, 2000) || 'That did not work.')
  }
}

/** The longest message in a teammate's chat, in bytes. */
const MOST_MESSAGE = 48 * 1024

/** ChatView's own calls for a chat that is handed to this person. `run(what, requestId)` does one thing. */
export function handedCalls(run, newId) {
  const say = (kind) => async (_chat, words, _pointed, _attachments, { requestId, dismissQuestions } = {}) => {
    const said = words.trim()
    if (new TextEncoder().encode(said).length > MOST_MESSAGE) throw new Error('This message is too long for a teammate’s chat. Make it shorter.')
    return run({ do: kind, text: said, ...(kind === 'steer' ? { dismiss_questions: dismissQuestions === true } : {}) }, requestId ?? newId())
  }
  const once = (what) => run(what, newId())
  return {
    sendPrompt: say('send'),
    queueMessage: say('queue'),
    steerMessage: say('steer'),
    removeQueued: (_chat, item) => once({ do: 'unqueue', item }),
    steerQueued: (_chat, item) => once({ do: 'steer_queued', item }),
    resumeQueue: () => once({ do: 'resume_queue' }),
    interruptChat: () => once({ do: 'interrupt' }),
    answerDecision: (decision, answer) => once({ do: 'answer', decision, ...(typeof answer === 'string' ? { choice: answer } : { reply: answer }) }),
  }
}

/** What was said from the start, or as much of its end as a new chat takes. */
export async function wholeShared(ask, live, signal, { most = MOST, pages = MOST_PAGES } = {}) {
  let all = live.events
  let at = live.before
  for (let left = pages; at != null && left > 0; left -= 1) {
    const said = saidInShared(all)
    if (newestThatFit(said, most).length < said.length) break
    signal?.throwIfAborted()
    const page = await readPage(ask, { before: at, part: live.part }, signal)
    if (page.part !== live.part) throw new Error('This chat just changed. Try again.')
    all = mergeEvents(page.events, all)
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
export function sharedChat(row, live, over = false) {
  const stands = over ? null : live?.handed?.chat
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
  chat.status = live.working && !over ? 'running' : 'idle'
  // Nothing can be sent, stopped or answered once the sharing ended.
  if (over) {
    Object.assign(chat, { over: true, resumable: true })
    retireLiveItems(chat, null)
  }
  if (stands) {
    // The computer that runs it says how it stands, whatever was read of it.
    const { status, running, lastError, queue, queuePaused } = chatFromSession({ id: chat.id, ...stands })
    Object.assign(chat, { status, running, lastError, queue, queuePaused, handed: true, resumable: true })
  }
  return chat
}

const bytesOf = (text) => Uint8Array.from(atob(text), (letter) => letter.charCodeAt(0))

/** A picture's kind by its first bytes, whatever the other computer calls it. */
function pictureKind(bytes) {
  const starts = (letters, at = 0) => [...letters].every((letter, i) => bytes[at + i] === letter.charCodeAt(0))
  if (starts('\x89PNG\r\n\x1a\n')) return 'image/png'
  if (starts('\xff\xd8\xff')) return 'image/jpeg'
  if (starts('GIF87a') || starts('GIF89a')) return 'image/gif'
  if (starts('RIFF') && starts('WEBP', 8)) return 'image/webp'
  return null
}

const MOST_PICTURE = 32 * 1024 * 1024
const MOST_PARTS = 400

/** A picture of one of the messages, which comes in parts. */
export async function sharedPicture(ask, blob, signal) {
  const parts = []
  let have = 0
  let type = null
  while (parts.length < MOST_PARTS) {
    const part = await ask({ q: 'picture', blob, offset: have }, signal)
    const bytes = bytesOf(text(part?.data))
    const size = count(part?.size)
    if (!parts.length) type = pictureKind(bytes)
    if (!type || !bytes.length || size == null || size > MOST_PICTURE) break
    parts.push(bytes)
    have += bytes.length
    if (have === size) return new Blob(parts, { type })
    if (have > size) break
  }
  throw new Error('This picture could not be read.')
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
  // Another person names these pictures, so they are never mixed with your own.
  own.pictures = chatId
  return own
}

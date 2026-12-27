// Messages that were sent and are not settled yet. Pressing Enter moves the
// words and their pictures out of the message box and in here, so the box
// holds only what is written next. A message leaves when it went through; one
// that did not stays, with its reason, until the person sends it again, takes
// it back into an empty box or removes it.
//
// Each record is kept with its draft (composer-drafts.js), so both last
// through a reload and leave together on sign-out. Pictures are in memory
// only, as they are in the box.

import { newRequestId } from './api/daemon.js'
import { addAttachment, attachments, moveAttachments, removeAttachment } from './attachments.js'
import { composerDrafts } from './composer-drafts.js'
import { composerChatId } from './composer-scope.js'
import { canTryAgain, sendProblem } from './send-problem.js'

const HELD = '#held'
export const heldSlot = (key) => `${key}${HELD}`

const NONE = Object.freeze([])
/// How long a sent message stands in for the one the chat has yet to show.
const STAND_IN_MS = 8000
const CUT_OFF = 'RMA was reloaded while this was being sent, so it may not have been sent.'
const NO_PICTURES = 'Its attachments were not kept.'
export const AFTER_FAILED = 'Not sent, because the message before it was not sent.'

const parse = (raw) => {
  if (!raw) return NONE
  try {
    const rows = JSON.parse(raw)
    return Array.isArray(rows) ? rows.filter((row) => row && typeof row.id === 'string' && typeof row.text === 'string') : NONE
  } catch {
    return NONE
  }
}

/// Whether the chat shows the message already: the person's own words, after
/// the last message there was when it was sent. `after` is null for a chat
/// that had none; a record that never knew its place has no `place`.
export function hasArrived({ place, said }, { timeline = [], queue = [] } = {}) {
  if (!place) return false
  const same = (text) => String(text ?? '').trim() === String(said ?? '').trim()
  const from = place.after == null ? -1 : timeline.findIndex((item) => item.id === place.after)
  if (place.after != null && from < 0) return false
  return timeline.some((item, at) => at > from && item.kind === 'message' && item.role === 'user' && !item.origin && same(item.text))
    || queue.some((item) => !place.queued?.includes(item.id) && same(item.text))
}

/// Where a chat stands now, for `hasArrived` to look past later.
export const placeIn = ({ timeline = [], queue = [] } = {}) => ({
  after: timeline.findLast((item) => item.kind === 'message' && item.role === 'user')?.id ?? null,
  queued: queue.map((item) => item.id),
})

export function createOutbox({ drafts, box = { list: attachments, add: addAttachment, remove: removeAttachment, move: moveAttachments } }) {
  // What this page is holding: id -> { key, items }. A record without an entry
  // was left by a page that is gone.
  const held = new Map()
  // The last send of each box, so messages go one at a time and in order.
  const lines = new Map()
  const shown = new Map()

  const rows = (key) => parse(drafts.read(heldSlot(key)))
  const save = (key, next) => drafts.write(heldSlot(key), next.length ? JSON.stringify(next) : '')
  const patch = (id, change) => {
    const key = held.get(id)?.key
    if (key == null) return null
    const now = rows(key)
    const row = now.find((each) => each.id === id)
    if (!row) return null
    const next = { ...row, ...change }
    save(key, now.map((each) => (each === row ? next : each)))
    return next
  }

  // A record as the screen shows it.
  const read = (row) => {
    const live = held.get(row.id)
    const items = live?.items ?? NONE
    const lost = !live && row.pictures > 0
    if (row.state === 'sent' || (live && row.state === 'sending')) return { ...row, items }
    const why = row.state === 'sending' ? CUT_OFF : row.why
    return {
      ...row, items, state: 'failed', unsure: row.state === 'sending' || row.unsure === true,
      why: lost ? `${why} ${NO_PICTURES}` : why,
      again: !lost && (row.state === 'sending' || row.again === true),
    }
  }

  /// The box's own held messages, oldest first. The same list until one changes.
  const list = (key) => {
    const raw = drafts.read(heldSlot(key))
    if (!raw) return NONE
    const known = shown.get(key)
    if (known?.raw === raw) return known.rows
    const next = parse(raw).filter((row) => row.state !== 'sent' || held.has(row.id)).map(read)
    shown.set(key, { raw, rows: next })
    return next
  }

  let unsent = new Set()
  /// The chats that hold a message that was not sent. The same set until one changes.
  const chatsUnsent = () => {
    const next = new Set(drafts.keys().filter((slot) => slot.endsWith(HELD))
      .map((slot) => slot.slice(0, -HELD.length))
      .filter((key) => list(key).some((message) => message.state === 'failed'))
      .map(composerChatId))
    if (next.size !== unsent.size || [...next].some((id) => !unsent.has(id))) unsent = next
    return unsent
  }

  /// Take what is in the box, all of it, and leave the box empty. `text` is
  /// for words that never were in the box (a starter), which it then keeps.
  const take = (key, { text = null, way = null } = {}) => {
    const own = text == null
    const items = own ? [...box.list(key)] : []
    const row = {
      id: newRequestId(), text: own ? drafts.read(key) : text, way, state: 'sending', pictures: items.length, tries: 0, said: null, place: null, asked: null,
    }
    held.set(row.id, { key, items })
    // Held first: whoever watches the draft sees it empty because it was sent.
    save(key, [...rows(key), row])
    if (own) {
      drafts.write(key, '')
      for (const item of items) box.remove(key, item.id)
    }
    return { ...row, items }
  }

  const find = (key, id) => {
    const row = rows(key).find((each) => each.id === id)
    return row && { ...row, items: held.get(id)?.items ?? [] }
  }

  const drop = (key, id) => {
    held.delete(id)
    save(key, rows(key).filter((each) => each.id !== id))
  }

  /// Put a held message back in its box to be changed. Only into an empty one:
  /// two messages are never joined.
  const edit = (key, id) => {
    const row = find(key, id)
    if (!row || drafts.read(key).trim() || box.list(key).length) return false
    drafts.write(key, row.text)
    for (const { id: _old, ...item } of row.items) box.add(item, key)
    drop(key, id)
    return true
  }

  // It went through. In a chat it stays in view until the chat's own copy is
  // there, which can take a moment longer than the answer.
  const settled = (id) => {
    const { key } = held.get(id) ?? {}
    const row = key != null && find(key, id)
    if (!row) return
    if (!row.place || !row.said || row.going === 'answer') return drop(key, id)
    patch(id, { state: 'sent' })
    const timer = setTimeout(() => { if (held.has(id)) drop(held.get(id).key, id) }, STAND_IN_MS)
    timer.unref?.()
  }

  const settle = (id, err, instant) => {
    const { key } = held.get(id) ?? {}
    if (key == null) return { went: false, why: null }
    const why = err === AFTER_FAILED ? err : sendProblem(err)
    const again = err === AFTER_FAILED || canTryAgain(err)
    // Refused before the key press was over, so nothing can have been typed
    // since: the box has its words back as if they had never left.
    if (instant() && !again && edit(key, id)) return { went: false, why }
    const unsure = Boolean(err?.requestId)
    const row = find(key, id)
    patch(id, {
      state: 'failed', why, again, unsure,
      // Nobody answered: another try carries the same id and goes the same
      // way, so the daemon answers from its record instead of doing it twice.
      asked: unsure ? { way: row?.asked?.way ?? null, what: row?.asked?.what ?? null, requestId: err.requestId } : null,
    })
    return { went: false, why: null }
  }

  /// Send a held message with `work(message, { behind, after })`, once the ones
  /// before it are through. `behind` is true when it waited for one, and
  /// `after` is what that one's work answered. Resolves to `{ went, why }`:
  /// `why` is set when the words are back in the box.
  const send = (id, work) => {
    const { key } = held.get(id)
    const before = lines.get(key)
    let now = true
    setTimeout(() => { now = false })
    const mine = (async () => {
      try {
        const last = before ? await before : null
        if (last && !last.went) return settle(id, AFTER_FAILED, () => false)
        const at = held.get(id)
        const message = at && find(at.key, id)
        // Signed out, or removed, while it waited.
        if (!message) return { went: false, why: null }
        const answer = await work(message, { behind: Boolean(before), after: last?.answer })
        settled(id)
        return { went: true, why: null, answer }
      } catch (err) {
        return settle(id, err, () => now)
      }
    })()
    lines.set(key, mine)
    mine.finally(() => { for (const [at, last] of lines) if (last === mine) lines.delete(at) })
    return mine
  }

  /// Send a message that failed, once more.
  const retry = (key, id, work) => {
    const row = find(key, id)
    if (!row) return Promise.resolve({ went: false, why: null })
    held.set(id, held.get(id) ?? { key, items: [] })
    patch(id, { state: 'sending', tries: (row.tries ?? 0) + 1, why: null, again: false, unsure: false })
    return send(id, work)
  }

  /// The way and the request id for asking now: those of the last ask when it
  /// got no answer and asks the same thing. Making a chat also names the ask
  /// that then brings it this message (`first`), so both survive a reload.
  const asking = (id, way, what = null) => {
    const row = find(held.get(id)?.key, id)
    const same = row?.asked && JSON.stringify(row.asked.what) === JSON.stringify(what) ? row.asked : null
    const asked = same ? { ...same, way: same.way ?? way } : { way, what, requestId: newRequestId(), ...(way === 'create' ? { first: newRequestId() } : {}) }
    patch(id, { asked })
    return asked
  }

  // The chat is made: what is left to ask is to bring it the message, under the
  // id that was sent with it. Another chat's ids mean nothing here.
  const inChat = (asked) => (asked?.first ? { way: 'prompt', what: null, requestId: asked.first } : null)

  /// Words and pictures of one box go on in another: a chat that was made, or
  /// went on, somewhere else. Messages on their way always go along; `all`
  /// takes the ones that failed too, when nothing will show the old box, and
  /// `same` says the new box asks for the same thing as the old one.
  const move = (from, to, { place = null, all = false, same = false } = {}) => {
    if (from === to) return
    const going = rows(from).filter((row) => all || (held.has(row.id) && row.state === 'sending'))
    for (const row of going) {
      const at = held.get(row.id)
      if (at) at.key = to
    }
    if (going.length) {
      save(to, [...rows(to), ...going.map((row) => ({ ...row, place, asked: same ? row.asked : inChat(row.asked) }))])
      save(from, rows(from).filter((row) => !going.some((each) => each.id === row.id)))
    }
    const line = lines.get(from)
    if (line) {
      lines.delete(from)
      const there = lines.get(to)
      lines.set(to, there ? Promise.all([there, line]).then(([, last]) => last) : line)
    }
  }

  /// The box a message is in now, or null.
  const where = (id) => held.get(id)?.key ?? null

  return { list, chatsUnsent, where, take, send, retry, asking, edit, drop, move, note: patch, subscribe: drafts.subscribe }
}

export const outbox = createOutbox({ drafts: composerDrafts })

/// Everything unsent at one box goes on at another: its draft, its pictures
/// and what is on its way.
export function moveComposer(from, to, options) {
  composerDrafts.move(from, to)
  moveAttachments(from, to)
  outbox.move(from, to, options)
}

/// Whether a box has anything of the person's: written, attached or held.
export const hasUnsent = (key) => composerDrafts.read(key) !== '' || attachments(key).length > 0 || outbox.list(key).some((message) => message.state !== 'sent')

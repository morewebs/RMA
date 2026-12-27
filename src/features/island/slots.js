// What is in the island: one slot for the main App, up to four more the person
// chose, and any other App or Bot while it is busy. Pure.

import { isCommandRun, shellInner } from '../../command-card.js'
import { toolHint, toolLabel } from '../../quiet-rail.js'

export const MAX_SLOTS = 4
export const MAX_STEPS = 20
/** How long a finished mark stays on a face. */
export const FINISHED_MS = 5200
export const DEFAULT_MAIN = 'app:claude'
export const APP_ORDER = ['claude', 'codex', 'grok', 'pi', 'opencode', 'agy', 'kilo', 'muse', 'freehand']

const SLOT_ID = /^(app|bot):[\w.@-]+$/
const isSlotId = (id) => typeof id === 'string' && SLOT_ID.test(id)
const isApp = (id) => isSlotId(id) && id.startsWith('app:')

/** `known` drops what this Machine no longer has, such as a deleted Bot. */
export function sanitizeSlots({ mainApp, slots } = {}, known = () => true) {
  const main = isApp(mainApp) && known(mainApp) ? mainApp : DEFAULT_MAIN
  const kept = [...new Set((slots ?? []).filter((id) => isSlotId(id) && id !== main && known(id)))]
  return { mainApp: main, slots: kept.slice(0, MAX_SLOTS) }
}

/** The new list, or null when nothing changes: the main App, an unknown id, a fifth. */
export function toggleSlot({ mainApp, slots }, id) {
  if (id === mainApp || !isSlotId(id)) return null
  if (slots.includes(id)) return slots.filter((slot) => slot !== id)
  return slots.length >= MAX_SLOTS ? null : [...slots, id]
}

export function chooseMainApp({ slots }, id) {
  return isApp(id) ? { mainApp: id, slots: slots.filter((slot) => slot !== id) } : null
}

export const slotIdOf = (chat) => (chat.botId ? `bot:${chat.botId}` : `app:${chat.harness}`)
const isBusy = (status) => status === 'working' || status === 'starting' || status === 'waiting'

/**
 * Adds what a list of chats cannot say: when each one's turn started, whether
 * it was seen running, and whether it has just finished or has failed since it
 * was last looked at. The first sight of a chat is the picture, not news.
 */
export function createSlotTracker({ now = () => Date.now() } = {}) {
  const known = new Map()
  const left = (entry) => (entry.doneAt == null ? 0 : Math.max(0, entry.doneAt + FINISHED_MS - now()))
  return {
    observe(chats) {
      const present = new Set()
      const out = chats.map((chat) => {
        present.add(chat.id)
        const before = known.get(chat.id)
        const busy = isBusy(chat.status) || Boolean(chat.attention)
        let turnAt = before?.turnAt ?? chat.updatedAt
        let badge = before?.badge ?? null
        let doneAt = before?.doneAt ?? null
        if (before && busy && !before.busy) turnAt = chat.updatedAt
        if (busy) {
          badge = null
          doneAt = null
        } else if (before && chat.status === 'failed' && before.status !== 'failed') {
          badge = 'failed'
          doneAt = null
        } else if (before?.busy && chat.status === 'idle' && !chat.cutOff) {
          badge = 'finished'
          doneAt = now()
        }
        const entry = { busy, status: chat.status, turnAt, badge, doneAt, ran: busy || Boolean(before?.ran) }
        if (badge === 'finished' && !left(entry)) entry.badge = null
        known.set(chat.id, entry)
        return { ...chat, turnAt, badge: entry.badge, ran: entry.ran, fresh: left(entry) > 0 }
      })
      for (const id of known.keys()) if (!present.has(id)) known.delete(id)
      return out
    },
    /** Milliseconds until the next finished mark goes, or null with none up. */
    expiresIn() {
      const waits = [...known.values()].map(left).filter((ms) => ms > 0)
      return waits.length ? Math.min(...waits) : null
    },
    /** The mark goes; the face stays until its time is up. */
    seen(chatId) {
      const entry = known.get(chatId)
      if (entry) entry.badge = null
    },
  }
}

const rank = (id) => {
  const [kind, key] = id.split(/:(.*)/s)
  if (kind === 'bot') return APP_ORDER.length
  const at = APP_ORDER.indexOf(key)
  return at === -1 ? -1 : at
}

const latest = (chats) => chats.sort((a, b) => b.turnAt - a.turnAt)[0] ?? null

/**
 * A waiting chat holds the slot; else the one whose turn started last among
 * those with something to show. A slot that stays on screen (`kept`) then
 * holds on to its last turn, for its final words.
 */
function slotChat(chats, kept = false, front = false) {
  const waiting = chats.filter((chat) => chat.attention)
    .sort((a, b) => (a.attention.since ?? 0) - (b.attention.since ?? 0))
  if (waiting.length) return waiting[0]
  return latest(chats.filter((chat) => isBusy(chat.status) || chat.badge || chat.fresh
    // A failure being read does not vanish from under the pointer.
    || (front && chat.ran && chat.status === 'failed')))
    ?? (kept ? latest(chats.filter((chat) => chat.ran)) : null)
}

const stateOf = (chat) => {
  if (!chat) return 'idle'
  if (chat.attention) return 'waiting'
  return isBusy(chat.status) ? 'working' : chat.badge ?? 'idle'
}

/** The slots on screen, in order: main, then Apps outside the catalog, then catalog order. */
export function islandSlots(prefs, chats, { front = null, known } = {}) {
  const { mainApp, slots } = sanitizeSlots(prefs, known)
  const bySlot = new Map()
  for (const chat of chats) {
    const id = slotIdOf(chat)
    bySlot.set(id, [...(bySlot.get(id) ?? []), chat])
  }
  const declared = new Set([mainApp, ...slots])
  const ids = [...declared]
  for (const [id, own] of bySlot) if (!declared.has(id) && slotChat(own, false, id === front)) ids.push(id)
  return ids
    .sort((a, b) => (a === mainApp ? -1 : b === mainApp ? 1 : rank(a) - rank(b)))
    .map((id) => {
      const chat = slotChat(bySlot.get(id) ?? [], declared.has(id), id === front)
      return { id, chat, state: stateOf(chat) }
    })
}

export const otherSlots = (slots, focus, most = 4) => slots.filter((slot) => slot.id !== focus).slice(0, most)

export function cycleSlot(slots, current, delta) {
  if (!slots.length) return null
  const at = Math.max(0, slots.findIndex((slot) => slot.id === current))
  return slots[(((at + delta) % slots.length) + slots.length) % slots.length].id
}

export const slotByNumber = (slots, n) => slots[n - 1]?.id ?? null

export function openingView({ request, slots }) {
  if (request) return 'request'
  return slots.some((slot) => slot.chat || slot.state !== 'idle') ? 'overview' : 'empty'
}

/** What pressing a face does. The one holding the request always shows its card. */
export function pressSlot(slot, { requestChatId = null, clickOpens = false, shift = false }) {
  if (requestChatId && slot.chat?.id === requestChatId) return { view: 'request', open: null }
  return { view: 'overview', open: slot.chat && (shift || clickOpens) ? { popout: shift } : null }
}

/** A request's slot comes to the front, remembering the one that was there first. */
export const requestFocus = ({ focus, remembered }, slotId) => ({ focus: slotId, remembered: remembered ?? focus })

export function restoreFocus({ focus, remembered }, slots) {
  return { focus: slots.some((slot) => slot.id === remembered) ? remembered : focus, remembered: null }
}

const oneLine = (text) => String(text ?? '').replace(/\s+/g, ' ').trim()

/** The turn in front: its latest step, how many it has taken, and its last words once over. */
export function turnDetail(chat, status) {
  const timeline = chat?.timeline ?? []
  const from = timeline.findLastIndex((item) => item.kind === 'message' && item.role === 'user')
  const turn = timeline.slice(from + 1)
  const tools = turn.filter((item) => item.kind === 'tool')
  const tool = tools.at(-1)
  let line = null
  if (tool) {
    const hint = isCommandRun(tool.input) ? shellInner(tool.input.command) : toolHint(tool)
    line = oneLine([toolLabel(tool), hint].filter(Boolean).join(' '))
  }
  const steps = Math.min(tools.length, MAX_STEPS)
  const said = isBusy(status) ? null : turn.findLast((item) => item.kind === 'message' && item.role === 'agent')
  return { line, step: steps, steps, final: said ? oneLine(said.text) || null : null }
}

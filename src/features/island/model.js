// What the page draws from the chats and the preferences: the slots, which
// request has the card, and each slot's name. Pure.

import { chatFromSession, foldEvents } from '../../state/reducer.js'
import { harnessName } from '../../harness-names.js'

/**
 * The chat whose request has the card. It keeps it until that request is gone,
 * then the oldest of the rest takes it. Nothing on an offline Machine is here.
 */
export function requestOf(chats, current) {
  const waiting = chats.filter((chat) => chat.attention)
    .sort((a, b) => (a.attention.since ?? 0) - (b.attention.since ?? 0))
  const keyOf = (chat) => `${chat.id}:${chat.attention.id ?? chat.attention.since}`
  const chat = waiting.find((c) => keyOf(c) === current) ?? waiting[0]
  const queued = waiting.reduce((sum, c) => sum + (c.attention.count ?? 1), 0)
  return chat ? { key: keyOf(chat), chat, others: queued - 1 } : null
}

const filled = (value) => value && typeof value === 'object' && Object.keys(value).length > 0

/** Each App sends what it wants to do in its own place. */
function asked(request) {
  const raw = request?.params?.toolCall?.rawInput
  const command = request?.command ?? raw?.command
  if (typeof command === 'string' && command) return { command }
  if (Array.isArray(command) && command.length) return { command: command.join(' ') }
  if (filled(raw)) return raw
  const resources = request?.resources ?? request?.patterns
  if (Array.isArray(resources) && resources.length) return { resources }
  return typeof request?.message === 'string' && request.message ? request.message : null
}

/**
 * The chat's blocking request as the conversation's card reads one: the one the
 * list named (`wanted`), else the oldest.
 */
export function decisionItem(chatId, decisions, wanted = null) {
  const open = (decisions ?? []).filter((d) => d.state === 'pending'
    && d.harness_request?.openremote_nonblocking_question !== true)
    .sort((a, b) => (a.created_at ?? 0) - (b.created_at ?? 0))
  const pending = open.find((d) => d.id === wanted) ?? open[0]
  if (!pending) return null
  const chat = chatFromSession({ id: chatId })
  const item = foldEvents(chat, [{ type: 'decision.requested', decision: pending }]).timeline[0] ?? null
  // Some Apps send this beside the request's ids, not under `input`. The
  // conversation shows it on the tool row; the island has only this card.
  if (item && !item.input) item.input = asked(pending.harness_request)
  return item
}

export function slotName(slotId, bots) {
  const [kind, key] = slotId.split(/:(.*)/s)
  if (kind === 'app') return harnessName(key)
  return bots.find((bot) => bot.id === key)?.name ?? key
}

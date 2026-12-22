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
  return chat ? { key: keyOf(chat), chat, others: waiting.length - 1 } : null
}

/** The oldest of the chat's blocking requests, as the conversation's card reads one. */
export function decisionItem(chatId, decisions) {
  const pending = (decisions ?? []).filter((d) => d.state === 'pending'
    && d.harness_request?.openremote_nonblocking_question !== true)
    .sort((a, b) => (a.created_at ?? 0) - (b.created_at ?? 0))[0]
  if (!pending) return null
  const chat = chatFromSession({ id: chatId })
  const item = foldEvents(chat, [{ type: 'decision.requested', decision: pending }]).timeline[0] ?? null
  // Codex sends the command beside the request's ids, not under `input`. The
  // conversation shows it on the tool row; the island has only this card.
  const command = pending.harness_request?.command
  if (item && !item.input && typeof command === 'string' && command) item.input = { command }
  return item
}

export function slotName(slotId, bots) {
  const [kind, key] = slotId.split(/:(.*)/s)
  if (kind === 'app') return harnessName(key)
  return bots.find((bot) => bot.id === key)?.name ?? key
}

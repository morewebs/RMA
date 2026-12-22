// One line of requests across every chat, oldest first, as needs-you.js
// orders it (so a rename cannot move anything), and the rules a surface with
// one card follows. Pure.

import { attentionForSession, needsYou } from '../../needs-you.js'

export const WATCHED_CAP = 5

/** One entry per waiting chat, in line order, from the console's sessions. */
export function requestLine({ sessions, chats, archived, devices, thisDevice } = {}) {
  const rows = (sessions ?? []).filter((session) => !archived?.has(session.id)).map((session) => ({
    id: session.id,
    updatedAt: session.updated_at ?? 0,
    attention: attentionForSession(session, chats?.[session.id]),
    offline: Boolean(session.executor && session.executor !== thisDevice
      && !(devices ?? []).find((device) => device.id === session.executor)?.online),
  }))
  return needsYou(rows).chats.map((row) => ({
    chatId: row.id,
    decisionId: row.attention.id ?? null,
    kind: row.attention.kind,
    since: row.attention.since,
    count: row.attention.count ?? 1,
  }))
}

/**
 * `{ position, total }` of one request among all that wait, or null when it is
 * the only one. `within` is its place among its own chat's pending requests.
 */
export function placeInLine(line, chatId, within = 0) {
  const at = line.findIndex((entry) => entry.chatId === chatId)
  const total = line.reduce((sum, entry) => sum + entry.count, 0)
  if (at < 0 || total < 2) return null
  return { position: line.slice(0, at).reduce((sum, entry) => sum + entry.count, 0) + within + 1, total }
}

/**
 * Which chat a surface follows. A request takes the focus and remembers the
 * chat followed before; an empty line gives it back, unless the person moved.
 */
export function followRequest(state, line) {
  const head = line[0]?.chatId ?? null
  const { followed = null, before = null, taken = null } = state ?? {}
  const moved = taken !== null && followed !== taken
  if (head) {
    if (head === taken && !moved) return { followed, before, taken }
    return { followed: head, before: taken === null || moved ? followed : before, taken: head }
  }
  if (taken === null) return { followed, before: null, taken: null }
  return { followed: moved ? followed : before, before: null, taken: null }
}

/** Watched requests are capped: past 5 the newest goes back to its App. */
export const admitWatched = (waiting) => waiting < WATCHED_CAP

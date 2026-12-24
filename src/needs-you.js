import { chatQuestion } from './chat-question.js'
import { isActive } from './status-words.js'

/// The name a title falls back to when the document carries none.
export const BASE_TITLE = 'RMA'

/// Whether one chat is waiting on a person.
///
/// A chat that is on screen has a live status, which is fresher than the
/// poll's: it answers first, so a question already answered does not linger in
/// the group for a poll beat. The poll covers every chat that is not on screen,
/// which is most of them.
export function isWaiting(liveStatus, polledStatus) {
  return (liveStatus ?? polledStatus) === 'waiting'
}

const stamp = (value) => Number.isFinite(value) ? value : 0
const byAge = (a, b) => stamp(a.since) - stamp(b.since)
  || String(a.id).localeCompare(String(b.id))

// Prefer the atomic index snapshot unless the stream has gone past its
// cursor. Several changes in one millisecond still have a defined order.
// Old snapshots fall back to wall time, status, and the loaded transcript.
export function attentionForSession(session, chat) {
  const snapshot = session.attention
  const modern = snapshot !== undefined
  const newer = Number.isSafeInteger(session.attention_head) && Number.isSafeInteger(chat?.foldedSeq)
    ? chat.foldedSeq >= session.attention_head
    : stamp(chat?.foldedAt) > stamp(session.updated_at)
  if (modern && (!newer || !Array.isArray(chat?.timeline))) return snapshot
  // A subagent can wait for an answer while the chat's own turn runs.
  const waiting = isWaiting(chat?.status, session.status)
  if (!waiting && !isActive(chat?.status ?? session.status)) return null
  const timeline = chat?.timeline ?? []
  const pending = timeline.filter(item => item.kind === 'decision' && item.pending
    && item.request?.openremote_nonblocking_question !== true
    && (waiting || item.request?.openremote_from_subagent === true))
  if (pending.length) {
    const first = pending.reduce((oldest, item) =>
      byAge({ since: item.requestedAt, id: item.id }, { since: oldest.requestedAt, id: oldest.id }) < 0
        ? item : oldest)
    const kind = first.decisionKind === 'approval' ? 'approval'
      : first.decisionKind === 'question' ? 'question' : 'request'
    const words = kind === 'question' ? chatQuestion(first)?.fields[0]?.text : null
    const normalized = words?.trim().replace(/\s+/g, ' ')
    const letters = normalized ? Array.from(normalized) : []
    const text = letters.length > 240 ? letters.slice(0, 240).join('') + '…' : normalized || null
    return { id: first.id, kind, since: first.requestedAt ?? session.updated_at, count: pending.length, text }
  }
  if (!waiting && snapshot?.from_subagent !== true) return null
  if (modern) {
    // A partial replay may not have reached the request yet. Only a known
    // retirement (or a new status above) can clear a modern snapshot.
    return snapshot && !timeline.some(item => item.kind === 'decision' && item.id === snapshot.id)
      ? snapshot : null
  }
  return { kind: 'request', since: session.updated_at, count: 1 }
}

export function isAttentionRow(row) {
  return Boolean(row && !row.offline && (row.attention !== undefined
    ? row.attention : isWaiting(row.liveStatus, row.polledStatus)))
}

// Oldest request first. Chat activity, such as a rename, cannot move a
// known blocker behind newer requests. Offline copies are never actionable.
export function needsYou(rows) {
  const chats = (rows ?? [])
    .filter(isAttentionRow)
    .sort((a, b) => byAge({ since: a.attention?.since ?? a.updatedAt, id: a.id },
      { since: b.attention?.since ?? b.updatedAt, id: b.id }))
  return { chats, count: chats.length }
}

/// The document title for one beat.
///
/// The console's own title is left exactly as it was while the window is being
/// looked at, and while nothing waits and nothing is unread. Only a window that
/// cannot be looked at wears the facts, and they go first, because a title that
/// is cut short keeps its beginning: the counts are the part that survives, and
/// the console's name may be the part that goes.
///
/// Two facts, not one: a chat whose harness is blocked on an answer is a
/// different thing from a chat whose work moved while nobody was reading, and
/// the title names both when both exist ("2 waiting, 3 unread - RMA").
/// A zero half is left out rather than printed, so the title never says "0".
export function attentionTitle(base, waiting, unread, visible) {
  const title = String(base ?? '')
  if (visible) return title
  const count = (value) => (typeof value === 'number' && Number.isFinite(value) && value > 0 ? Math.floor(value) : 0)
  const waitingCount = count(waiting)
  const unreadCount = count(unread)
  const parts = []
  if (waitingCount > 0) parts.push(`${waitingCount} waiting`)
  if (unreadCount > 0) parts.push(`${unreadCount} unread`)
  if (parts.length === 0) return title
  return `${parts.join(', ')} - ${title.trim() || BASE_TITLE}`
}

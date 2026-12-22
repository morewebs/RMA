// What the console already knows about every chat, read for news: a request
// that just arrived, a turn that just ended. Pure; NotifyWatcher feeds it.

import { attentionForSession } from '../../needs-you.js'
import { limitFrom, liveFacts, recordIsCurrent } from '../attention/live.js'
import { chatTitle } from '../../shape.js'
import { canonical } from '../../status-words.js'

// Older than this is history, not news: a computer waking from sleep or a
// machine coming back online does not ring for what happened long ago.
export const RECENT_MS = 10 * 60_000
const KEYS_KEPT = 1000

export function signalRows({ sessions, chats, archived, devices, thisDevice }) {
  return (sessions ?? []).map((session) => {
    const live = chats?.[session.id]
    // A transcript that is still replaying passes through old turns: its
    // status is news only once it has caught up with the list.
    const current = live && (Number.isSafeInteger(session.attention_head) && Number.isSafeInteger(live.foldedSeq)
      ? live.foldedSeq >= session.attention_head
      : (live.foldedAt ?? 0) > (session.updated_at ?? 0))
    const elsewhere = Boolean(session.executor && session.executor !== thisDevice)
    return {
      id: session.id,
      status: canonical((current ? live.status : null) ?? session.status),
      attention: attentionForSession(session, live),
      title: chatTitle({ title: live?.title ?? session.title }),
      harness: session.harness,
      updatedAt: session.updated_at ?? 0,
      offline: elsewhere && !(devices ?? []).find((device) => device.id === session.executor)?.online,
      archived: Boolean(archived?.has(session.id)),
      // A worker reports to its lead, and the lead's finish is the news.
      child: Boolean(session.parent?.chat),
      turnEnd: (current ? live.timeline?.at(-1)?.turnEnd : null) ?? null,
      // Read only for a turn that ended: its last words, or why it stopped.
      transcript: recordIsCurrent(session, live) ? live.timeline : null,
      error: session.last_error ?? '',
    }
  })
}

const requestKey = (row) => {
  if (!row.attention) return null
  return row.attention.id ? `request:${row.attention.id}` : `request:${row.id}:${row.attention.since}`
}

// A failure that is a usage limit is its own news. The card's line is the
// last thing the App said, or why it stopped, when the transcript is loaded.
function endedNews(row, ended) {
  const facts = row.transcript ? liveFacts(row.transcript, row.status, { error: row.error }) : null
  const failed = ended === 'failed'
  const limited = facts?.activity === 'limited' || (failed && !facts && Boolean(limitFrom(row.error)))
  const line = facts ? (failed ? facts.failure : facts.lastLine) : ''
  return { kind: limited ? 'limited' : ended, ...(line && { line }) }
}

export function createSignalTracker({ now = () => Date.now() } = {}) {
  let chats = new Map()
  let asked = new Set()
  let seeded = false

  const recent = (stamp) => Number.isFinite(stamp) && now() - stamp <= RECENT_MS

  function observe(rows) {
    const events = []
    const settle = (entry) => {
      if (entry?.request) events.push({ settle: entry.request })
    }
    const present = new Set()
    for (const row of rows) {
      present.add(row.id)
      // A copy whose machine is away has nothing trustworthy to say.
      if (row.offline) continue
      const before = chats.get(row.id)
      if (row.archived) {
        settle(before)
        chats.set(row.id, { status: row.status, request: null })
        continue
      }
      const request = requestKey(row)
      if (before?.request !== request) settle(before)
      chats.set(row.id, { status: row.status, request })
      // A chat that appears, just touched, has just been started.
      if (seeded && !before && !row.child && recent(row.updatedAt) && (row.status === 'starting' || row.status === 'working')) {
        events.push({ started: row.id })
      }
      const about = { chatId: row.id, harness: row.harness, title: row.title }
      if (request && request !== before?.request) {
        if (seeded && !asked.has(request) && (before || recent(row.attention.since))) {
          const question = row.attention.kind === 'question'
          events.push({ kind: question ? 'question' : 'approval', key: request, ...about, line: question ? row.attention.text ?? '' : '' })
        }
        asked.add(request)
        if (asked.size > KEYS_KEPT) asked.delete(asked.values().next().value)
      }
      if (!seeded || !before || row.child || !recent(row.updatedAt)) continue
      const ran = before.status === 'working' || before.status === 'waiting'
      let ended = null
      if (row.status === 'failed' && before.status !== 'failed') ended = 'failed'
      else if (ran && row.status === 'idle') {
        // A turn the person stopped is not news.
        if (row.turnEnd === 'failed') ended = 'failed'
        else if (row.turnEnd !== 'interrupted') ended = 'finished'
      }
      if (ended) events.push({ ...endedNews(row, ended), key: `${ended}:${row.id}:${row.updatedAt}`, ...about })
    }
    for (const [id, entry] of chats) {
      if (present.has(id)) continue
      settle(entry)
      chats.delete(id)
    }
    seeded = true
    return events
  }

  function reset() {
    chats = new Map()
    asked = new Set()
    seeded = false
  }

  return { observe, reset }
}

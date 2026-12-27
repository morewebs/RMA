// What the console already knows about every chat, read for news: a request
// that just arrived, a turn that just ended. Pure; NotifyWatcher feeds it.

import { chatLabel } from '../../bot-names.js'
import { attentionForSession } from '../../needs-you.js'
import { canonical } from '../../status-words.js'
import { limitLine } from '../../chat-limit.js'
import { harnessName } from '../../harness-names.js'

// Older than this is history, not news: a computer waking from sleep or a
// machine coming back online does not ring for what happened long ago.
export const RECENT_MS = 10 * 60_000
const KEYS_KEPT = 1000
// Two chats read one reset from the App's words, and may differ by a little.
const SAME_RESET_MS = 5 * 60_000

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
      title: chatLabel(session, live),
      harness: session.harness,
      updatedAt: session.updated_at ?? 0,
      offline: elsewhere && !(devices ?? []).find((device) => device.id === session.executor)?.online,
      archived: Boolean(archived?.has(session.id)),
      // A worker reports to its lead, and the lead's finish is the news.
      child: Boolean(session.parent?.chat),
      limit: (current ? live.limit : session.limit) ?? null,
      turnEnd: (current ? live.timeline?.at(-1)?.turnEnd : null) ?? null,
    }
  })
}

const requestKey = (row) => {
  if (!row.attention) return null
  return row.attention.id ? `request:${row.attention.id}` : `request:${row.id}:${row.attention.since}`
}

/** When the next limit that stopped a chat resets, or null. */
export function nextReset(rows, now = Date.now()) {
  const ahead = rows.filter((row) => !row.archived && !row.offline && !row.limit?.next && row.limit?.reset > now)
  return ahead.length ? Math.min(...ahead.map((row) => row.limit.reset)) : null
}

export function createSignalTracker({ now = () => Date.now() } = {}) {
  let chats = new Map()
  let asked = new Set()
  let resets = []
  let seeded = false

  // One word for the limit, however many chats it stopped.
  function newReset({ harness, app_account_id: account = null, reset }) {
    if (resets.some((had) => had.harness === harness && had.account === account && Math.abs(had.reset - reset) < SAME_RESET_MS)) return false
    resets = [...resets.slice(1 - KEYS_KEPT), { harness, account, reset }]
    return true
  }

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
      const { limit = null } = row
      const entry = { status: row.status, request, limited: limit?.since ?? null, ended: before?.ended ?? null, held: null }
      chats.set(row.id, entry)
      const about = { chatId: row.id, harness: row.harness, title: row.title }
      if (request && request !== before?.request) {
        if (seeded && !asked.has(request) && (before || recent(row.attention.since))) {
          const question = row.attention.kind === 'question'
          events.push({ kind: question ? 'question' : 'approval', key: request, ...about, line: question ? row.attention.text ?? '' : '' })
        }
        asked.add(request)
        if (asked.size > KEYS_KEPT) asked.delete(asked.values().next().value)
      }
      const stopped = Boolean(limit) && before?.limited !== limit.since
      if (seeded && before && stopped && !row.child && recent(limit.since)) {
        // The end of the turn this limit stopped is the same news.
        if (entry.ended) events.push({ settle: entry.ended })
        events.push({ kind: 'limited', key: `limited:${row.id}:${limit.since}`, ...about, line: limitLine(limit, harnessName(limit.harness), now()) })
      }
      // A chat that goes on by itself tells when it is done.
      if (Number.isFinite(limit?.reset) && limit.reset <= now() && !limit.next && !row.child && newReset(limit) && seeded && !stopped && recent(limit.reset)) {
        events.push({ kind: 'limited', key: `reset:${limit.harness}:${limit.app_account_id ?? ''}:${limit.reset}`, ...about, line: limitLine(limit, harnessName(limit.harness), now()) })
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
      // With a limit on it the turn did not finish, unless the limit goes in
      // the next moment: a good turn takes it off just after it ends.
      if (ended === 'finished' && limit) entry.held = `finished:${row.id}:${row.updatedAt}`
      else if (row.status === 'idle' && limit) entry.held = before.held
      else if (row.status === 'idle' && before.held) {
        events.push({ kind: 'finished', key: before.held, ...about })
        continue
      }
      if (!ended || limit) continue
      entry.ended = `${ended}:${row.id}:${row.updatedAt}`
      events.push({ kind: ended, key: entry.ended, ...about })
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
    resets = []
    seeded = false
  }

  return { observe, reset }
}

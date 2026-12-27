import assert from 'node:assert/strict'
import test from 'node:test'
import { RECENT_MS, createSignalTracker, nextReset, signalRows } from './signals.js'

const T = 1_000_000_000
const row = (over = {}) => ({ id: 'a', status: 'working', attention: null, title: 'Chat', harness: 'claude', updatedAt: T, ...over })
const tracker = () => createSignalTracker({ now: () => T })
const kinds = (events) => events.map((e) => e.kind ?? `settle ${e.settle}`)

test('the first picture is never news', () => {
  const t = tracker()
  assert.deepEqual(t.observe([row({ status: 'waiting', attention: { id: 'd1', kind: 'approval', since: T } }), row({ id: 'b', status: 'failed' })]), [])
})

test('an approval, then the next request in line, then settled', () => {
  const t = tracker()
  t.observe([row()])
  const first = t.observe([row({ status: 'waiting', attention: { id: 'd1', kind: 'approval', since: T } })])
  assert.deepEqual(kinds(first), ['approval'])
  assert.equal(first[0].key, 'request:d1')
  assert.equal(first[0].chatId, 'a')
  assert.deepEqual(t.observe([row({ status: 'waiting', attention: { id: 'd1', kind: 'approval', since: T } })]), [])
  const next = t.observe([row({ status: 'waiting', attention: { id: 'd2', kind: 'question', since: T, text: 'Which one?' } })])
  assert.deepEqual(kinds(next), ['settle request:d1', 'question'])
  assert.equal(next[1].line, 'Which one?')
  assert.deepEqual(kinds(t.observe([row()])), ['settle request:d2'])
})

test('a request seen before does not come back', () => {
  const t = tracker()
  t.observe([row()])
  const waiting = row({ status: 'waiting', attention: { id: 'd1', kind: 'approval', since: T } })
  t.observe([waiting])
  t.observe([])
  assert.deepEqual(kinds(t.observe([waiting])), [])
})

test('a turn that ends is finished, a failure is failed, a stop is neither', () => {
  const t = tracker()
  t.observe([row()])
  assert.deepEqual(kinds(t.observe([row({ status: 'idle', updatedAt: T + 1 })])), ['finished'])
  assert.deepEqual(t.observe([row({ status: 'idle', updatedAt: T + 2 })]), [])
  t.observe([row()])
  assert.deepEqual(kinds(t.observe([row({ status: 'failed' })])), ['failed'])
  t.observe([row()])
  assert.deepEqual(t.observe([row({ status: 'stopped' })]), [])
})

test('the transcript knows an interrupted or failed turn', () => {
  const t = tracker()
  t.observe([row()])
  assert.deepEqual(t.observe([row({ status: 'idle', turnEnd: 'interrupted' })]), [])
  t.observe([row()])
  assert.deepEqual(kinds(t.observe([row({ status: 'idle', turnEnd: 'failed' })])), ['failed'])
})

test('workers, archived and offline chats', () => {
  const t = tracker()
  t.observe([row({ child: true }), row({ id: 'b' }), row({ id: 'c' })])
  const events = t.observe([
    row({ child: true, status: 'idle' }),
    row({ id: 'b', status: 'idle', archived: true }),
    row({ id: 'c', status: 'idle', offline: true }),
  ])
  assert.deepEqual(events, [])
  assert.deepEqual(kinds(t.observe([row({ id: 'c', status: 'idle' })])), ['finished'])
  const asking = t.observe([row({ child: true, status: 'waiting', attention: { id: 'w', kind: 'approval', since: T } })])
  assert.ok(kinds(asking).includes('approval'))
})

test('a chat that appears later asks only for a recent request', () => {
  const t = tracker()
  t.observe([])
  assert.deepEqual(kinds(t.observe([row({ status: 'waiting', attention: { id: 'n', kind: 'approval', since: T } })])), ['approval'])
  assert.deepEqual(t.observe([row({ id: 'b', status: 'waiting', attention: { id: 'o', kind: 'approval', since: T - RECENT_MS - 1 } })]).filter((e) => e.kind), [])
  assert.deepEqual(t.observe([row({ id: 'c', status: 'failed' })]).filter((e) => e.kind), [])
})

test('a finish that is old news (a computer waking) is dropped', () => {
  const t = createSignalTracker({ now: () => T + RECENT_MS * 2 })
  t.observe([row()])
  assert.deepEqual(t.observe([row({ status: 'idle' })]), [])
})

const limit = (over = {}) => ({ harness: 'claude', since: T, reset: null, ...over })

test('a turn a limit stopped is limited, not failed or finished', () => {
  const t = tracker()
  t.observe([row(), row({ id: 'b' })])
  const both = t.observe([row({ status: 'failed', limit: limit() }), row({ id: 'b', status: 'idle', limit: limit() })])
  assert.deepEqual(kinds(both), ['limited', 'limited'])
  assert.match(both[0].line, /limit is reached/)
  assert.deepEqual(t.observe([row({ status: 'failed', limit: limit() }), row({ id: 'b', status: 'idle', limit: limit() })]), [])
})

test('a limit that arrives after the failure takes the failure back', () => {
  const t = tracker()
  t.observe([row()])
  const [failed] = t.observe([row({ status: 'failed' })])
  const later = t.observe([row({ status: 'failed', limit: limit() })])
  assert.deepEqual(kinds(later), [`settle ${failed.key}`, 'limited'])
})

test('a turn that got past its limit is finished once the limit goes', () => {
  const t = tracker()
  t.observe([row()])
  assert.deepEqual(kinds(t.observe([row({ limit: limit() })])), ['limited'])
  assert.deepEqual(t.observe([row({ status: 'idle', limit: limit() })]), [])
  assert.deepEqual(t.observe([row({ status: 'idle', limit: limit() })]), [])
  assert.deepEqual(kinds(t.observe([row({ status: 'idle' })])), ['finished'])
  assert.deepEqual(t.observe([row({ status: 'idle' })]), [])
})

test('a reset is told once for all the chats it stopped', () => {
  let at = T
  const t = createSignalTracker({ now: () => at })
  const rows = [row({ status: 'failed', limit: limit({ reset: T + 1000 }) }), row({ id: 'b', status: 'failed', limit: limit({ reset: T + 1500 }) })]
  t.observe(rows)
  assert.equal(nextReset(rows, T), T + 1000)
  at = T + 2000
  assert.equal(nextReset(rows, at), null)
  const told = t.observe(rows)
  assert.deepEqual(kinds(told), ['limited'])
  assert.match(told[0].line, /has reset/)
  assert.deepEqual(t.observe(rows), [])
})

test('a reset is no news on the first look, unknown, long ago, or for a chat that goes on by itself', () => {
  const past = [row({ status: 'failed', limit: limit({ since: T - 10, reset: T - 5 }) })]
  const t = tracker()
  t.observe(past)
  assert.deepEqual(t.observe(past), [])
  let at = T
  const other = createSignalTracker({ now: () => at })
  const rows = [
    row({ status: 'failed', limit: limit() }),
    row({ id: 'b', status: 'failed', limit: limit({ reset: T + 5, next: { at: T + 5 } }) }),
    row({ id: 'c', status: 'failed', child: true, limit: limit({ reset: T + 5 }) }),
  ]
  other.observe(rows)
  at = T + 10
  assert.deepEqual(other.observe(rows), [])
  assert.equal(nextReset(rows.slice(0, 2), T), null)
})

test('reset makes the next picture the first again', () => {
  const t = tracker()
  t.observe([row()])
  t.reset()
  assert.deepEqual(t.observe([row({ status: 'idle' })]), [])
})

test('rows come from the console: a caught-up live status first, archived, away and worker marked', () => {
  const rows = signalRows({
    sessions: [
      { id: 'a', status: 'idle', title: ' T ', harness: 'codex', updated_at: 5, attention: null },
      { id: 'b', status: 'working', executor: 'other', parent: { chat: 'a' }, updated_at: 5 },
    ],
    chats: { a: { status: 'running', foldedAt: 6, timeline: [{ turnEnd: 'failed' }] } },
    archived: new Set(['b']),
    devices: [{ id: 'other', online: false }],
    thisDevice: 'me',
  })
  assert.deepEqual(rows.map((r) => [r.id, r.status, r.offline, r.child, r.archived]), [['a', 'working', false, false, false], ['b', 'working', true, true, true]])
  assert.equal(rows[0].title, 'T')
  assert.equal(rows[0].turnEnd, 'failed')
})

test('a transcript still replaying old turns is not news', () => {
  const session = { id: 'a', status: 'idle', harness: 'claude', updated_at: T, attention: null, attention_head: 20 }
  const rowsAt = (live) => signalRows({ sessions: [session], chats: { a: live }, devices: [] })
  const old = { status: 'working', foldedSeq: 4, foldedAt: T - 5000, timeline: [{ turnEnd: 'failed' }] }
  assert.equal(rowsAt(old)[0].status, 'idle')
  assert.equal(rowsAt(old)[0].turnEnd, null)
  const t = tracker()
  t.observe(rowsAt(undefined))
  t.observe(rowsAt(old))
  assert.deepEqual(t.observe(rowsAt({ status: 'idle', foldedSeq: 20, foldedAt: T, timeline: [] })), [])
})

test('a live stream that has caught up answers before the next list', () => {
  const session = { id: 'a', status: 'working', harness: 'claude', updated_at: T, attention: null, attention_head: 20 }
  const live = { status: 'idle', foldedSeq: 22, foldedAt: T + 10, timeline: [{ turnEnd: 'interrupted' }] }
  const [fresh] = signalRows({ sessions: [session], chats: { a: live }, devices: [] })
  assert.deepEqual([fresh.status, fresh.turnEnd], ['idle', 'interrupted'])
  // So does its limit, which the list may not know yet or still have.
  const limited = signalRows({ sessions: [session], chats: { a: { ...live, limit: limit() } }, devices: [] })
  assert.deepEqual(limited[0].limit, limit())
  const over = signalRows({ sessions: [{ ...session, limit: limit() }], chats: { a: { ...live, limit: null } }, devices: [] })
  assert.equal(over[0].limit, null)
  // A list from before the daemon sent a head is compared by time instead.
  const { attention_head: _, ...older } = session
  assert.equal(signalRows({ sessions: [older], chats: { a: live }, devices: [] })[0].status, 'idle')
  assert.equal(signalRows({ sessions: [older], chats: { a: { ...live, foldedAt: T - 1 } }, devices: [] })[0].status, 'working')
})

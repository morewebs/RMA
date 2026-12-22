import assert from 'node:assert/strict'
import test from 'node:test'
import { RECENT_MS, createSignalTracker, signalRows } from './signals.js'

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
  // A list from before the daemon sent a head is compared by time instead.
  const { attention_head: _, ...older } = session
  assert.equal(signalRows({ sessions: [older], chats: { a: live }, devices: [] })[0].status, 'idle')
  assert.equal(signalRows({ sessions: [older], chats: { a: { ...live, foldedAt: T - 1 } }, devices: [] })[0].status, 'working')
})

test('a finish carries the last line, a failure its reason, a limit its own kind', () => {
  const prompt = { kind: 'message', role: 'user', text: 'go' }
  const said = { kind: 'message', role: 'agent', text: 'All **done**.' }
  const failed = (reason) => ({ kind: 'message', turnEnd: 'failed', reason })
  const end = (over) => {
    const t = tracker()
    t.observe([row()])
    const [event] = t.observe([row({ updatedAt: T + 1, ...over })])
    return [event.kind, event.line]
  }
  assert.deepEqual(end({ status: 'idle', transcript: [prompt, said] }), ['finished', 'All done.'])
  assert.deepEqual(end({ status: 'idle', turnEnd: 'failed', transcript: [prompt, failed('disk full')] }), ['failed', 'disk full'])
  assert.deepEqual(end({ status: 'idle', turnEnd: 'failed', transcript: [prompt, failed('usage limit reached')] }), ['limited', undefined])
  assert.deepEqual(end({ status: 'failed', error: 'API Error: 429' }), ['limited', undefined])
  assert.deepEqual(end({ status: 'idle' }), ['finished', undefined])
})

test('a chat that appears already working has been started', () => {
  const t = tracker()
  assert.deepEqual(t.observe([row()]), [], 'the first picture is not news')
  assert.deepEqual(t.observe([row(), row({ id: 'new' })]), [{ started: 'new' }])
  assert.deepEqual(t.observe([row(), row({ id: 'new' }), row({ id: 'w', child: true }), row({ id: 'old', updatedAt: T - RECENT_MS - 1 })]), [])
})

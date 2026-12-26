import assert from 'node:assert/strict'
import test from 'node:test'
import { RETRY_MS, SETTLE_MS, createListGate, detailQueue, listedChats } from './chat-details.js'

const row = (id, more = {}) => ({ id, executor: 'm1', source: 'm1', updatedAt: 1, ...more })
const named = (row) => Boolean(row.harness)

test('a list whose chats are all named opens at once', () => {
  const gate = createListGate()
  const round = gate.round({ rows: [row('a', { harness: 'claude' })], known: named, asked: ['m1'], heard: ['m1'], now: 0 })
  assert.deepEqual([round.open, round.late.size], [true, 0])
})

test('an older computer\'s chats are waited for, and no longer than the limit', () => {
  const gate = createListGate()
  const rows = [row('a', { harness: 'claude' }), row('b'), row('c')]
  const ask = (now, more = {}) => gate.round({ rows, known: named, asked: ['m1'], heard: ['m1'], now, ...more })
  assert.equal(ask(0).open, false)
  assert.equal(ask(SETTLE_MS - 1).open, false)
  const opened = ask(SETTLE_MS)
  assert.equal(opened.open, true)
  assert.deepEqual([...opened.late], ['b', 'c'])
  // Their names arrive: they still wait for the person, or rows would move.
  const later = ask(SETTLE_MS + 1, { rows: rows.map((each) => ({ ...each, harness: 'claude' })) })
  assert.deepEqual([...later.late], ['b', 'c'])
  gate.show()
  assert.equal(ask(SETTLE_MS + 2).late.size, 0, 'and a chat made later is never late')
})

test('the list waits for every computer and for the projects', () => {
  const rows = [row('a', { harness: 'claude' })]
  const gate = createListGate()
  assert.equal(gate.round({ rows, known: named, asked: ['m1', 'm2'], heard: ['m1'], now: 0 }).open, false)
  assert.equal(gate.round({ rows, known: named, asked: ['m1', 'm2'], heard: ['m1', 'm2'], projects: false, now: 1 }).open, false)
  assert.equal(gate.round({ rows, known: named, asked: ['m1', 'm2'], heard: ['m1', 'm2'], now: 2 }).open, true)
})

test('a computer that answers after the list opened brings its chats as late ones, once', () => {
  const gate = createListGate()
  const mine = row('a', { harness: 'claude' })
  const slow = row('b', { harness: 'codex', executor: 'm2', source: 'm2' })
  gate.round({ rows: [mine], known: named, asked: ['m1', 'm2'], heard: ['m1'], now: 0 })
  assert.equal(gate.round({ rows: [mine], known: named, asked: ['m1', 'm2'], heard: ['m1'], now: SETTLE_MS }).open, true)
  const both = { rows: [mine, slow], known: named, asked: ['m1', 'm2'], heard: ['m1', 'm2'] }
  assert.deepEqual([...gate.round(both).late], ['b'])
  assert.equal(gate.round({ ...both, rows: [mine] }).late.size, 0, 'a chat that was deleted is not late')
})

test('logs are read for what the person looks for first, then newest first, archived last', () => {
  const rows = [
    row('old', { created_at: 1 }), row('new', { created_at: 9 }), row('pin', { created_at: 2 }),
    row('away', { created_at: 20 }), row('done', { harness: 'claude' }), row('busy'), row('failed'),
  ]
  const queue = detailQueue(rows, {
    known: named, reading: new Set(['busy']), readAt: new Map([['failed', 1000]]),
    first: ['pin'], last: new Set(['away']), now: 1000 + RETRY_MS - 1,
  })
  assert.deepEqual(queue.map(({ id }) => id), ['pin', 'new', 'old', 'away'])
  assert.ok(detailQueue(rows, { known: named, readAt: new Map([['failed', 1000]]), now: 1000 + RETRY_MS }).some(({ id }) => id === 'failed'))
})

test('rows named one batch at a time wait for the list, and a chat started here does not', () => {
  const sessions = [{ id: 'read' }, { id: 'unread', detailsPending: true }, { id: 'mine' }]
  const ids = (options) => listedChats(sessions, options).map(({ id }) => id)
  assert.deepEqual(ids({ open: false }), [])
  assert.deepEqual(ids({ open: false, madeHere: (id) => id === 'mine' }), ['mine'])
  assert.deepEqual(ids({ open: true }), ['read', 'mine'])
  const all = [{ id: 'a' }, { id: 'b' }]
  assert.equal(listedChats(all, { open: true }), all, 'the same list when nothing is held back')
})

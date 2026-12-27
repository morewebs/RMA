import assert from 'node:assert/strict'
import test from 'node:test'
import { HERE, createLowTracker, devicesAtWork } from './low-limits.js'

const NOW = 1_000_000_000_000
const usage = (left, over = {}) => [{ app: 'claude', id: null, status: 'ok', windows: [{ label: 'Weekly limit', group: null, period: 'weekly', left, reset: NOW + 3_600_000 }], ...over }]

test('a limit that falls below a tenth is told once', () => {
  const t = createLowTracker()
  assert.deepEqual(t.observe(HERE, usage(14), NOW), [])
  const [event, ...more] = t.observe(HERE, usage(9), NOW)
  assert.equal(event.title, 'Claude Code: 9% left')
  assert.match(event.line, /^The weekly limit is nearly used up\. It resets /)
  assert.equal(event.harness, 'claude')
  assert.deepEqual(more, [])
  assert.deepEqual(t.observe(HERE, usage(7), NOW), [])
  // A number that wobbles does not tell twice, a new week does.
  t.observe(HERE, usage(11), NOW)
  assert.deepEqual(t.observe(HERE, usage(9), NOW), [])
  t.observe(HERE, usage(100), NOW)
  assert.equal(t.observe(HERE, usage(5), NOW).length, 1)
})

test('the first look, a used-up limit and old numbers are not news', () => {
  const t = createLowTracker()
  assert.deepEqual(t.observe(HERE, usage(4), NOW), [])
  assert.deepEqual(t.observe('other', usage(50), NOW), [])
  assert.deepEqual(t.observe('other', usage(3, { status: 'offline' }), NOW), [])
  assert.deepEqual(t.observe('other', usage(0), NOW), [])
})

test('only computers with a chat at work are asked', () => {
  const sessions = [{ id: 'a', executor: 'me' }, { id: 'b', executor: 'far' }, { id: 'c' }, { id: 'd', executor: 'off' }]
  const rows = (over) => sessions.map(({ id }) => ({ id, status: over[id] ?? 'idle', offline: id === 'd' }))
  assert.equal(devicesAtWork(sessions, rows({}), 'me'), null)
  assert.equal(devicesAtWork(sessions, rows({ a: 'working', c: 'working' }), 'me'), HERE)
  assert.equal(devicesAtWork(sessions, rows({ a: 'working', b: 'working', d: 'working' }), 'me'), `far,${HERE}`)
})

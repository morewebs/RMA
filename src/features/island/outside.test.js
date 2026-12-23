import assert from 'node:assert/strict'
import { test } from 'node:test'
import { QUIET_MS, isOutside, outsideDetail, outsideKey, outsideRows } from './outside.js'

const id = (n) => String(n).padStart(32, '0')
const row = (n, extra = {}) => ({ id: id(n), app: 'claude', title: `Chat ${n}`, updated_at: 1000, ...extra })

test('a chat outside RMA reads as working or idle, and never as waiting', () => {
  const [busy, idle] = outsideRows([row(1, { running: true }), row(2, { app: 'codex' })], 1000)
  assert.deepEqual([busy.status, busy.harness, busy.attention, busy.outside], ['working', 'claude', null, true])
  assert.deepEqual([idle.status, idle.harness], ['idle', 'codex'])
  assert.equal(isOutside(busy), true)
  assert.equal(outsideKey(busy.id), id(1))
  assert.equal(isOutside({ id: '01910000-0000-7000-8000-000000000001' }), false)
})

test('chats RMA runs itself, archived and unreadable ones are left out', () => {
  const rows = [row(1, { managed: true }), row(2, { rma_session_id: 'x' }), row(3, { archived: true }), row(4, { conflict: true })]
  assert.deepEqual(outsideRows(rows), [])
  assert.deepEqual(outsideRows(undefined), [])
})

test('one that fell silent mid-turn was cut off, not finished', () => {
  const at = (now, running) => outsideRows([row(1, { running })], now)[0].cutOff
  assert.equal(at(2000, false), false)
  assert.equal(at(1001 + QUIET_MS, false), true)
  assert.equal(at(1001 + QUIET_MS, true), false)
})

test('the line is what the App said last in this turn', () => {
  const items = [
    { role: 'assistant', text: 'Before' }, { role: 'user', text: 'Fix it' },
    { role: 'assistant', text: 'Looking\n at it' }, { role: 'tool', text: 'Tool activity' },
  ]
  assert.equal(outsideDetail(items, true).line, 'Looking at it')
  assert.equal(outsideDetail(items, false).final, 'Looking at it')
  assert.equal(outsideDetail(items.slice(0, 2), true).line, null)
  assert.deepEqual(outsideDetail(undefined, true), { line: null, step: 0, steps: 0, final: null })
})

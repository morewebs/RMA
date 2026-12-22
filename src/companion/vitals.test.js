import assert from 'node:assert/strict'
import test from 'node:test'
import { describe, dotKind, moodFrom, pluggedInWhileLow } from './vitals.js'

test('one high reading is not busy, two are', () => {
  assert.equal(moodFrom({ cpu: 0.95 }, { cpu: 0.5 }).busy, 0)
  const busy = (cpu) => moodFrom({ cpu }, { cpu: 0.9 }).busy
  assert.ok(Math.abs(busy(0.8) - 2 / 3) < 1e-9)
  assert.equal(busy(0.9), 1)
  assert.equal(busy(1), 1)
})

test('battery, heat and memory map to their levels', () => {
  const battery = (percent, charging = false) => moodFrom({ battery: { percent, charging } })
  assert.equal(battery(20).tired, 0)
  assert.equal(battery(19).tired, 1)
  assert.equal(battery(10).asleep, false)
  assert.equal(battery(9).asleep, true)
  assert.equal(battery(5, true).asleep, false)
  assert.deepEqual([moodFrom({ thermal: 'serious' }).hot, moodFrom({ memory: 'warning' }).full], [0.8, 0.6])
  assert.equal(moodFrom(null, null, 0.7).tired, 0.7)
})

test('the line says at most two things, most telling first', () => {
  const readings = { cpu: 0.94, processes: ['node', 'Chrome', 'x'], thermal: 'serious', memory: 'critical' }
  const mood = moodFrom(readings, { cpu: 0.9 })
  assert.equal(describe(mood, readings), 'CPU 94 % · node, Chrome · Hot')
  assert.equal(dotKind(mood, readings), 'hot')
  const flat = { battery: { percent: 14, charging: false } }
  assert.equal(describe(moodFrom(flat), flat), 'Battery 14 %')
  assert.equal(dotKind(moodFrom(flat), flat), 'battery')
  assert.equal(describe(moodFrom({}), {}), '')
})

test('plugging in while low is an edge', () => {
  const at = (percent, charging) => ({ battery: { percent, charging } })
  assert.equal(pluggedInWhileLow(at(14, false), at(14, true)), true)
  assert.equal(pluggedInWhileLow(at(50, false), at(50, true)), false)
  assert.equal(pluggedInWhileLow(at(14, true), at(15, true)), false)
})

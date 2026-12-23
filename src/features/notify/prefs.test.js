import assert from 'node:assert/strict'
import test from 'node:test'
import { NOTIFY_KEY, createNotifyStore, isQuietAt, quietTimes } from './prefs.js'

const memory = () => {
  const map = new Map()
  return { getItem: (k) => map.get(k) ?? null, setItem: (k, v) => map.set(k, String(v)) }
}
const at = (h, m = 0) => new Date(2026, 0, 5, h, m)

test('defaults: cards on, push off, quiet hours off at 22:00 to 08:00', () => {
  const prefs = createNotifyStore({ storage: memory() }).read()
  assert.equal(prefs.cards, true)
  assert.deepEqual(prefs.quiet, { on: false, from: 1320, to: 480 })
  assert.equal(prefs.kinds.approval.toast, true)
  assert.equal(prefs.kinds.approval.sound, true)
  assert.equal(prefs.kinds.approval.push, false)
})

test('a switch per kind and channel is kept', () => {
  const storage = memory()
  const store = createNotifyStore({ storage })
  assert.equal(store.setKind('finished', 'sound', false), true)
  assert.equal(createNotifyStore({ storage }).read().kinds.finished.sound, false)
  assert.equal(store.setKind('nope', 'sound', false), false)
  assert.equal(store.setKind('finished', 'nope', false), false)
})

test('damaged storage reads as the defaults and a refusal is reported', () => {
  const storage = memory()
  storage.setItem(NOTIFY_KEY, '{"cards":"x","quiet":{"from":9999,"to":17},"kinds":{"approval":{"toast":"no"}}}')
  const prefs = createNotifyStore({ storage }).read()
  assert.equal(prefs.cards, true)
  assert.deepEqual(prefs.quiet, { on: false, from: 1320, to: 480 })
  assert.equal(prefs.kinds.approval.toast, true)
  const full = { getItem: () => null, setItem: () => { throw new Error('full') } }
  assert.equal(createNotifyStore({ storage: full }).setCards(false), false)
})

test('quiet hours may cross midnight, and equal ends mean never', () => {
  const night = { on: true, from: 1320, to: 480 }
  assert.equal(isQuietAt(night, at(21, 59)), false)
  assert.equal(isQuietAt(night, at(22)), true)
  assert.equal(isQuietAt(night, at(3)), true)
  assert.equal(isQuietAt(night, at(8)), false)
  assert.equal(isQuietAt({ on: true, from: 540, to: 1020 }, at(12)), true)
  assert.equal(isQuietAt({ on: true, from: 600, to: 600 }, at(10)), false)
  assert.equal(isQuietAt({ ...night, on: false }, at(3)), false)
})

test('times are offered in half hour steps', () => {
  assert.equal(quietTimes().length, 48)
  assert.deepEqual(quietTimes().slice(0, 3), [0, 30, 60])
})

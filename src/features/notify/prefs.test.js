import assert from 'node:assert/strict'
import test from 'node:test'
import { NOTIFY_KEY, createNotifyStore, isQuietAt, moveSoundSwitches, quietTimes } from './prefs.js'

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
  assert.equal(prefs.system, true)
  assert.equal(prefs.kinds.approval.os, true)
  assert.equal(prefs.kinds.approval.push, false)
})

test('a switch per kind and channel is kept', () => {
  const storage = memory()
  const store = createNotifyStore({ storage })
  assert.equal(store.setKind('finished', 'os', false), true)
  assert.equal(createNotifyStore({ storage }).read().kinds.finished.os, false)
  assert.equal(store.setKind('nope', 'os', false), false)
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

test('a sound switched off under Notifications stays off in Sounds, once', () => {
  const storage = memory()
  storage.setItem(NOTIFY_KEY, '{"cards":false,"kinds":{"finished":{"sound":false,"toast":false},"failed":{"sound":true}}}')
  const off = []
  const sounds = { setCue: (name, on) => { off.push([name, on]); return true } }
  moveSoundSwitches(storage, sounds)
  assert.deepEqual(off, [['finished', false]])
  assert.deepEqual(JSON.parse(storage.getItem(NOTIFY_KEY)), { cards: false, kinds: { finished: { toast: false }, failed: {} } })
  moveSoundSwitches(storage, sounds)
  assert.equal(off.length, 1)
  storage.setItem(NOTIFY_KEY, '{')
  moveSoundSwitches(storage, sounds)
  moveSoundSwitches(null, sounds)
  assert.equal(off.length, 1)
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

import assert from 'node:assert/strict'
import test from 'node:test'
import { DEFAULT_VOLUME, MAX_VOLUME, createSoundStore, isCueOn, percentFromVolume, volumeFromPercent } from './store.js'

const memory = (initial = {}) => {
  const data = new Map(Object.entries(initial))
  return { data, getItem: (k) => data.get(k) ?? null, setItem: (k, v) => data.set(k, String(v)) }
}

test('sounds are on at 0.12 of a 0.2 range until the person says otherwise', () => {
  const store = createSoundStore({ storage: memory() })
  assert.deepEqual(store.read(), { on: true, volume: 0.12, cues: {}, files: {} })
  assert.equal(DEFAULT_VOLUME, 0.12)
  assert.equal(MAX_VOLUME, 0.2)
  assert.equal(percentFromVolume(DEFAULT_VOLUME), 60)
  assert.equal(volumeFromPercent(60), 0.12)
  assert.equal(volumeFromPercent(400), 0.2)
  assert.equal(volumeFromPercent(-1), 0)
})

test('writes keep what they do not name, and volume is clamped', () => {
  const store = createSoundStore({ storage: memory() })
  let told = 0
  const stop = store.subscribe(() => told++)
  assert.equal(store.write({ volume: 3 }), true)
  assert.equal(store.setCue('finish', false), true)
  assert.equal(store.setCue('nothing', false), false)
  assert.deepEqual(store.read(), { on: true, volume: 0.2, cues: { finished: false }, files: {} })
  assert.equal(store.read(), store.read(), 'the same object until something changes')
  assert.equal(told, 2)
  stop()
  store.write({ on: false })
  assert.equal(told, 2)
})

test('damaged or refusing storage falls back without inventing a change', () => {
  assert.equal(createSoundStore({ storage: memory({ 'openremote-sounds': '{' }) }).read().on, true)
  const odd = createSoundStore({ storage: memory({ 'openremote-sounds': '{"on":"no","volume":"loud","cues":{"tick":0,"pop":false}}' }) })
  assert.deepEqual(odd.read(), { on: true, volume: 0.12, cues: { pop: false }, files: {} })
  const refusing = createSoundStore({ storage: { getItem: () => null, setItem: () => { throw new Error('full') } } })
  assert.equal(refusing.write({ on: false }), false)
  assert.equal(createSoundStore({ storage: null }).write({ on: false }), false)
})

test('a dictation start cue is on by default on macOS only', () => {
  const prefs = createSoundStore({ storage: memory() }).read()
  assert.equal(isCueOn(prefs, 'voice-dictate-start'), false)
  assert.equal(isCueOn(prefs, 'voice-dictate-start', { mac: true }), true)
  assert.equal(isCueOn(prefs, 'approval'), true)
  assert.equal(isCueOn({ ...prefs, cues: { 'voice-dictate-start': true } }, 'voice-dictate-start'), true)
  assert.equal(isCueOn({ ...prefs, cues: { approval: false } }, 'approval'), false)
})

test('a file of the person’s own is remembered by name, per cue', () => {
  const storage = memory()
  const store = createSoundStore({ storage })
  assert.equal(store.setFile('finished', { name: 'bell.wav', at: 5 }), true)
  store.setFile('open', { name: 'whoosh.mp3', at: 6 })
  assert.deepEqual(createSoundStore({ storage }).read().files, { finished: { name: 'bell.wav', at: 5 }, open: { name: 'whoosh.mp3', at: 6 } })
  store.setFile('finished', null)
  assert.deepEqual(store.read().files, { open: { name: 'whoosh.mp3', at: 6 } })
  const odd = createSoundStore({ storage: memory({ 'openremote-sounds': '{"files":{"finished":"x","nothing":{"name":"a"},"failed":{"name":"b"}}}' }) })
  assert.deepEqual(odd.read().files, { failed: { name: 'b', at: 0 } })
})

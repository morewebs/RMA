import assert from 'node:assert/strict'
import test from 'node:test'
import { DEFAULTS, readPrefs, setCompanionPrefs } from './prefs.js'

const store = (initial, { refuse = false } = {}) => {
  let value = initial
  return { getItem: () => value, setItem: (_key, v) => { if (refuse) throw new Error('full'); value = v } }
}

test('the Studio is off and headers are on until chosen otherwise', () => {
  assert.deepEqual(readPrefs(store(null)), DEFAULTS)
  assert.equal(DEFAULTS.studio, false)
  assert.equal(DEFAULTS.headers, true)
})

test('a damaged field reads as its default without taking the rest', () => {
  assert.deepEqual(readPrefs(store('{"look":7,"studio":true}')), { ...DEFAULTS, studio: true })
  assert.deepEqual(readPrefs(store('not json')), DEFAULTS)
})

test('a refused write says so', () => {
  assert.equal(setCompanionPrefs({ studio: true }, store(null, { refuse: true })), false)
  const kept = store(null)
  assert.equal(setCompanionPrefs({ look: 'none' }, kept), true)
  assert.equal(readPrefs(kept).look, 'none')
})

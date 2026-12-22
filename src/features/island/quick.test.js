import assert from 'node:assert/strict'
import { test } from 'node:test'
import { quickModel } from './quick.js'

const model = (over = {}) => quickModel({ autoFoldSeconds: 15, sound: { on: true }, connected: true, cloud: null, ...over })

test('a segment is chosen only when the delay is exactly 10, 15 or 30', () => {
  assert.equal(model().selected, 15)
  assert.equal(model({ autoFoldSeconds: 30 }).selected, 30)
  assert.equal(model({ autoFoldSeconds: 20 }).selected, null)
})

test('the volume dims while sound is off', () => {
  assert.equal(model().dim, false)
  assert.equal(model({ sound: { on: false } }).dim, true)
})

test('badges tell this Machine and Cloud apart', () => {
  const tones = (over) => model(over).badges.map((b) => `${b.id}:${b.tone}`)
  assert.deepEqual(tones(), ['machine:green', 'cloud:muted'])
  assert.deepEqual(tones({ connected: false, cloud: 'online' }), ['machine:red', 'cloud:green'])
  assert.deepEqual(tones({ cloud: 'signed-out' }), ['machine:green', 'cloud:muted'])
  assert.deepEqual(tones({ cloud: 'error' }), ['machine:green', 'cloud:red'])
  // On its way is not a fault either.
  assert.deepEqual(tones({ cloud: 'connecting' }), ['machine:green', 'cloud:muted'])
  assert.deepEqual(tones({ cloud: 'offline' }), ['machine:green', 'cloud:red'])
  // Not read yet is not a fault.
  assert.deepEqual(tones({ connected: null }), ['machine:muted', 'cloud:muted'])
})

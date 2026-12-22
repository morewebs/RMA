import assert from 'node:assert/strict'
import test from 'node:test'
import { armedAt } from './guard.js'

test('a card is armed 600 ms after it shows', () => {
  assert.equal(armedAt(1000, 1599), false)
  assert.equal(armedAt(1000, 1600), true)
})

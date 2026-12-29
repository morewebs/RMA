import assert from 'node:assert/strict'
import test from 'node:test'
import { ALLOW, ASK, DENY, answerFor, answerPatch, answersLine } from './worker-machines.js'

test('a machine nobody answered for asks first', () => {
  assert.equal(answerFor({ a: true, b: false }, 'a'), ALLOW)
  assert.equal(answerFor({ a: true, b: false }, 'b'), DENY)
  assert.equal(answerFor({ a: true }, 'c'), ASK)
  assert.equal(answerFor(undefined, 'c'), ASK)
})

test('a change names its own machine only, and asking first takes the answer back', () => {
  assert.deepEqual(answerPatch('a', ALLOW), { machines: { a: true } })
  assert.deepEqual(answerPatch('a', DENY), { machines: { a: false } })
  assert.deepEqual(answerPatch('a', ASK), { machines: { a: null } })
})

test('the answers read as one line', () => {
  const rows = [{ id: 'a' }, { id: 'b' }, { id: 'c' }]
  assert.equal(answersLine({}, rows), 'Asks you first.')
  assert.equal(answersLine({ a: true }, rows), 'Allowed on 1, asks first on the rest.')
  assert.equal(answersLine({ b: false }, rows), 'Not allowed on 1, asks first on the rest.')
  assert.equal(answersLine({ a: true, b: false }, rows), 'Allowed on 1, not allowed on 1, asks first on the rest.')
  assert.equal(answersLine({ a: true, b: false, c: true }, rows), 'Allowed on 2, not allowed on 1.')
  assert.equal(answersLine({ a: true, b: true, c: true }, rows), 'Allowed on all of them.')
  assert.equal(answersLine({ a: false }, rows.slice(0, 1)), 'Not allowed.')
  // An answer for a machine that is no longer there counts for nothing.
  assert.equal(answersLine({ gone: true }, rows), 'Asks you first.')
})

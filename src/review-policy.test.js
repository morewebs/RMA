import assert from 'node:assert/strict'
import test from 'node:test'
import { ASK_DELAY_MS, MIN_AGE_MS, MOMENTS_NEEDED, afterAsking, countMoment, newReviewState, shouldAsk } from './review-policy.js'

const moments = (count) => Array.from({ length: count }).reduce((state) => countMoment(state, 1000), newReviewState())
const store = { version: '1.0.0', now: 1000 + MIN_AGE_MS, fromStore: true }

test('five decisions and three days, from a store install only', () => {
  assert.equal(MOMENTS_NEEDED, 5)
  assert.equal(ASK_DELAY_MS, 2500)
  assert.equal(shouldAsk(moments(4), store), false)
  assert.equal(shouldAsk(moments(5), store), true)
  assert.equal(shouldAsk(moments(5), { ...store, now: store.now - 1 }), false)
  assert.equal(shouldAsk(moments(5), { ...store, fromStore: false }), false)
})

test('once per version, counting again from zero', () => {
  const asked = afterAsking('1.0.0')
  assert.equal(asked.moments, 0)
  const again = Array.from({ length: 5 }).reduce((state) => countMoment(state, 1000), asked)
  assert.equal(shouldAsk(again, store), false)
  assert.equal(shouldAsk(again, { ...store, version: '1.1.0' }), true)
})

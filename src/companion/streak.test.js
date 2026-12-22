import assert from 'node:assert/strict'
import test from 'node:test'
import { createStreak } from './streak.js'

const MIN = 60_000
function worked(minutes) {
  const streak = createStreak()
  for (let m = 0; m <= minutes; m += 19) streak.activity(m * MIN)
  streak.activity(minutes * MIN)
  return streak
}

test('sleepy at 2 h, very sleepy at 3 h', () => {
  assert.equal(worked(119).tiredness(119 * MIN), 0)
  assert.equal(worked(120).tiredness(120 * MIN), 0.7)
  assert.equal(worked(180).tiredness(180 * MIN), 1)
})

test('a 20 minute gap or absence starts over', () => {
  assert.equal(worked(180).tiredness(200 * MIN), 0)
  const streak = worked(180)
  assert.equal(streak.tiredness(181 * MIN, 20 * MIN), 0)
  streak.activity(182 * MIN)
  assert.equal(streak.tiredness(183 * MIN), 0)
})

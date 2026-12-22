import assert from 'node:assert/strict'
import test from 'node:test'
import {
  ageLabel, codexResetsLabel, dominantUsed, effectiveLeft, isStale, isWeekly, resetPassed, weeklyResetLabel,
} from './usage-plan.js'

const NOW = new Date(2026, 9, 5, 12, 0).getTime()

test('a window whose reset has passed counts as unused', () => {
  assert.equal(effectiveLeft({ left: 3, reset: NOW - 1 }, NOW), 100)
  assert.equal(effectiveLeft({ left: 3, reset: NOW }, NOW), 100)
  assert.equal(effectiveLeft({ left: 3, reset: NOW + 1 }, NOW), 3)
  assert.equal(effectiveLeft({ left: 3, reset: null }, NOW), 3)
  assert.equal(resetPassed({ reset: null }, NOW), false)
})

test('the headline is the tighter of the 5-hour and weekly windows', () => {
  const account = { windows: [
    { label: '5-hour limit', left: 80 }, { label: 'Weekly limit', left: 35 }, { label: 'Weekly Sonnet', left: 1 },
  ] }
  assert.equal(dominantUsed(account, NOW), 65)
  assert.equal(dominantUsed({ windows: [{ label: 'Weekly', left: 10, reset: NOW - 1 }, { label: '5-hour limit', left: 60 }] }, NOW), 40)
  assert.equal(dominantUsed({ windows: [] }, NOW), null)
})

test('the age of the numbers reads in whole minutes, then whole hours', () => {
  assert.equal(ageLabel(NOW - 59_000, NOW), 'updated just now')
  assert.equal(ageLabel(NOW - 60_000, NOW), 'updated 1 min ago')
  assert.equal(ageLabel(NOW - 59 * 60_000 - 59_000, NOW), 'updated 59 min ago')
  assert.equal(ageLabel(NOW - 3 * 3_600_000 - 100, NOW), 'updated 3 h ago')
  assert.equal(ageLabel(NOW + 5000, NOW), 'updated just now')
  assert.equal(ageLabel(undefined, NOW), null)
  assert.equal(ageLabel(null, NOW), null)
})

test('numbers are stale from one minute old', () => {
  assert.equal(isStale(NOW - 59_999, NOW), false)
  assert.equal(isStale(NOW - 60_000, NOW), true)
  assert.equal(isStale(null, NOW), true)
})

test('a weekly window says which day and time it resets', () => {
  assert.equal(isWeekly('Weekly Opus'), true)
  assert.equal(isWeekly('5-hour limit'), false)
  const monday = new Date(2026, 9, 12, 9, 0).getTime()
  assert.match(weeklyResetLabel(monday), /^Resets Mon 0?9:00/)
  assert.equal(weeklyResetLabel(null), null)
})

test('free resets say how many, until when, or that nothing was reported', () => {
  const until = new Date(2026, 9, 9, 10, 0).getTime()
  assert.equal(codexResetsLabel({ available: 2, expires_at: until }), '2 available · until Oct 9')
  assert.equal(codexResetsLabel({ available: 2, expires_at: null }), '2 available')
  assert.equal(codexResetsLabel({ available: 0, expires_at: until }), '0 available')
  assert.equal(codexResetsLabel(null), 'Not reported')
  assert.equal(codexResetsLabel(null, { checked: false }), 'Checking...')
})

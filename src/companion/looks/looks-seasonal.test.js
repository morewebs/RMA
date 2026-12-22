import assert from 'node:assert/strict'
import test from 'node:test'
import { createSeasonCache, easterDate, seasonalLook } from './seasonal.js'

const on = (y, m, d) => seasonalLook(new Date(y, m - 1, d, 12))

test('the fixed seasons and their edges', () => {
  assert.equal(on(2026, 12, 30), null)
  assert.equal(on(2026, 12, 31), 'new-year-hat')
  assert.equal(on(2027, 1, 2), 'new-year-hat')
  assert.equal(on(2027, 1, 3), null)
  assert.equal(on(2026, 12, 1), 'winter-hat')
  assert.equal(on(2026, 12, 26), 'winter-hat')
  assert.equal(on(2026, 12, 27), null)
  assert.equal(on(2026, 9, 30), null)
  assert.equal(on(2026, 10, 1), 'pointed-hat')
  assert.equal(on(2026, 11, 1), 'pointed-hat')
  assert.equal(on(2026, 11, 2), null)
  assert.equal(on(2026, 6, 20), null)
  assert.equal(on(2026, 6, 21), 'shades')
  assert.equal(on(2026, 8, 31), 'shades')
  assert.equal(on(2026, 9, 1), null)
})

test('spring runs from two days before Easter to the day after', () => {
  for (const [y, m, d] of [[2025, 4, 20], [2026, 4, 5], [2027, 3, 28]]) {
    assert.deepEqual(easterDate(y), [m, d])
    const days = (offset) => seasonalLook(new Date(y, m - 1, d + offset, 0, 30))
    assert.deepEqual([-3, -2, 0, 1, 2].map(days), [null, 'rabbit-ears', 'rabbit-ears', 'rabbit-ears', null])
  }
})

test('the season is worked out again on a new day', () => {
  const season = createSeasonCache()
  assert.equal(season(new Date(2026, 11, 26)), 'winter-hat')
  assert.equal(season(new Date(2026, 11, 27)), null)
})

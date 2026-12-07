import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import { effortIndexFromRatio, nextEffortIndex } from './effort-picker.js'

test('effortIndexFromRatio snaps cleanly across 2-6 tier scales', () => {
  assert.equal(effortIndexFromRatio(0, 6), 0)
  assert.equal(effortIndexFromRatio(0.2, 6), 1)
  assert.equal(effortIndexFromRatio(0.5, 5), 2)
  assert.equal(effortIndexFromRatio(1, 6), 5)
  assert.equal(effortIndexFromRatio(-0.5, 4), 0)
  assert.equal(effortIndexFromRatio(1.5, 4), 3)
  assert.equal(effortIndexFromRatio(0.5, 1), 0)
})

test('nextEffortIndex handles arrows, Home, and End', () => {
  assert.equal(nextEffortIndex(0, 'ArrowRight', 5), 1)
  assert.equal(nextEffortIndex(4, 'ArrowRight', 5), 4)
  assert.equal(nextEffortIndex(2, 'ArrowLeft', 5), 1)
  assert.equal(nextEffortIndex(0, 'ArrowLeft', 5), 0)
  assert.equal(nextEffortIndex(3, 'Home', 5), 0)
  assert.equal(nextEffortIndex(1, 'End', 5), 4)
  assert.equal(nextEffortIndex(1, 'Enter', 5), null)
})

test('EffortSlider keeps the clean sample structure: header controls, model link, and tactile slider', () => {
  const src = readFileSync(new URL('./NewChat.jsx', import.meta.url), 'utf8')
  const start = src.indexOf('export function EffortSlider(')
  const end = src.indexOf('const EMPTY_PROJECTS')
  const body = src.slice(start, end)
  assert.match(body, /role="slider"/)
  assert.match(body, /nc-effort-model/)
  assert.match(body, /nc-effort-fast/)
  assert.doesNotMatch(body, /nc-effort-cycle|ArrowClockwise/)
  assert.match(body, /effortIndexFromRatio/)
  assert.doesNotMatch(body, /Math\.random/)
  assert.doesNotMatch(body, /nc-effort-specks/)
})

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

test('the effort menu uses a native stepped control and keeps the model and fast actions', () => {
  const panel = readFileSync(new URL('./EffortPicker.jsx', import.meta.url), 'utf8')
  assert.match(panel, /type="range"/)
  assert.match(panel, /step=\{1\}/)
  assert.match(panel, /aria-valuetext=\{tier\}/)
  assert.match(panel, /setPointerCapture/)
  assert.match(panel, /onPointerUp=\{\(event\) => finishPointer\(event\)\}/)
  assert.match(panel, /fitTriggerPicker/)
  assert.match(panel, /onClick=\{onPickModel\}/)
  assert.match(panel, /aria-pressed=\{fast\}/)
})

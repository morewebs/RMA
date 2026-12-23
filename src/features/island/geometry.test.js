import assert from 'node:assert/strict'
import { test } from 'node:test'
import {
  OPEN, SHRINK_MS, clampAutoFold, clampFoldAway, contentHeight, countdownFraction, insideShape, shapeRect, shouldPushRect, shrinkDelay,
  targetSize,
} from './geometry.js'

test('each state has its size', () => {
  assert.deepEqual(targetSize('folded'), { w: 80, h: 24 })
  assert.deepEqual(targetSize('folded', { wake: true }), { w: 240, h: 6 })
  assert.deepEqual(targetSize('compact'), { w: 288, h: 32 })
  assert.deepEqual(targetSize('open'), { w: 640, h: 160 })
})

test('the shape hangs from the middle of the panel', () => {
  assert.deepEqual(shapeRect('compact'), { x: 216, y: 0, w: 288, h: 32 })
  assert.deepEqual(shapeRect('open'), { x: 40, y: 0, w: 640, h: 160 })
})

test('the shell hears of a shape only when it moved by half a pixel', () => {
  const rect = shapeRect('compact')
  assert.equal(shouldPushRect(null, rect), true)
  assert.equal(shouldPushRect(rect, { ...rect, w: 288.4 }), false)
  assert.equal(shouldPushRect(rect, { ...rect, h: 32.6 }), true)
})

test('the pointer counts as on the island within 14 px of the shape', () => {
  const rect = shapeRect('compact')
  assert.equal(insideShape({ x: 216 - 14, y: 46 }, rect), true)
  assert.equal(insideShape({ x: 216 - 15, y: 10 }, rect), false)
  assert.equal(insideShape({ x: 300, y: 47 }, rect), false)
  assert.equal(insideShape({ x: 300, y: -14 }, rect), true)
})

test('the countdown line shows in the last min(10, 0.6 * delay) seconds', () => {
  const at = (delay, secondsLeft) => countdownFraction(0, secondsLeft * 1000, delay)
  assert.equal(at(15, 9.1), null)
  assert.equal(at(15, 4.5), 0.5)
  assert.equal(at(30, 10.1), null)
  assert.equal(at(30, 5), 0.5)
  assert.equal(at(5, 3.1), null)
  assert.equal(at(5, 1.5), 0.5)
  assert.equal(countdownFraction(0, null, 15), null)
  assert.equal(countdownFraction(2000, 1000, 15), 0)
})

test('the delays are held to their ranges', () => {
  assert.deepEqual(['', 3, 60, 500, 'x'].map(clampAutoFold), [15, 5, 60, 120, 15])
  assert.deepEqual(['', 0, -2, 7.6, 'x'].map(clampFoldAway), [3, 3, 1, 7, 3])
})

test('the request card is taller with a picker, and the folded width follows its words', () => {
  assert.equal(targetSize('open', { view: 'request' }).h, 160)
  assert.equal(targetSize('open', { view: 'request', picker: true }).h, 200)
  assert.equal(targetSize('open', { view: 'changes' }).h, 300)
  assert.equal(targetSize('folded', { foldedWidth: 150 }).w, 150)
  assert.equal(targetSize('folded', { wake: true, foldedWidth: 150 }).w, 240)
})

test('a folded window grows at once and shrinks after the fold', () => {
  const small = { w: 80, h: 24 }
  const wide = { w: 200, h: 24 }
  assert.equal(shrinkDelay(true, small, wide), 0)
  assert.equal(shrinkDelay(true, { w: 240, h: 6 }, small), 0)
  assert.equal(shrinkDelay(true, wide, small), SHRINK_MS)
  assert.equal(shrinkDelay(false, small, wide), SHRINK_MS)
})

test('a menu opening in a bottom corner leaves what is on the card where it was', () => {
  const flags = { view: 'new', menu: true }
  // The shape grows upward there, so the card keeps its height and its place.
  assert.equal(contentHeight('open', { ...flags, position: 'bottom-right' }), OPEN.h)
  assert.equal(contentHeight('open', { ...flags, position: 'bottom-left' }), OPEN.h)
  // Everywhere else the card is as tall as the shape, as before.
  for (const position of ['top', 'top-left', 'top-right']) {
    assert.equal(contentHeight('open', { ...flags, position }), targetSize('open', { ...flags, position }).h, position)
  }
})

import assert from 'node:assert/strict'
import { test } from 'node:test'
import {
  PLACEMENTS, arcPoints, bubbleCentres, homeCentre, isCorner, peekWidth, placement, swapOrder, swapPoint,
} from './corner.js'
import { shapeRect, targetSize } from './geometry.js'

const OPEN = { w: 640, h: 260 }
const corners = PLACEMENTS.filter(isCorner)

test('an unknown position is the top centre', () => {
  assert.equal(placement('middle'), 'top')
  assert.equal(corners.length, 4)
})

test('a corner island rests as a 60 px tile and opens to 640 by 260 from its corner', () => {
  assert.deepEqual(targetSize('folded', { position: 'top-left', wake: true }), { w: 60, h: 60 })
  assert.deepEqual(targetSize('compact', { position: 'top-left' }), { w: 60, h: 60 })
  assert.deepEqual(targetSize('open', { position: 'top-left', view: 'overview' }), OPEN)
  assert.deepEqual(targetSize('open', { position: 'top-left', view: 'new' }), { w: 640, h: 160 })
  assert.deepEqual(shapeRect('compact', { position: 'bottom-right' }), { x: 660, y: 260, w: 60, h: 60 })
  assert.deepEqual(shapeRect('open', { position: 'top-right', view: 'overview' }), { x: 80, y: 0, w: 640, h: 260 })
})

test('hovered, the other chats come out along the edge, 40 px with 8 px between', () => {
  assert.equal(peekWidth(0), 60)
  assert.equal(peekWidth(3), 204)
  assert.deepEqual(targetSize('compact', { position: 'top-left', bubbles: 2 }), { w: 156, h: 60 })
  assert.deepEqual(bubbleCentres(2, 'top-left'), [{ x: 88, y: 30 }, { x: 136, y: 30 }])
  // Inwards, from a right corner: in the coordinates of the whole row.
  assert.deepEqual(bubbleCentres(2, 'top-right'), [{ x: 68, y: 30 }, { x: 20, y: 30 }])
})

test('the other faces sit on a quarter circle facing into the screen', () => {
  for (const corner of corners) {
    const points = arcPoints(5, corner, OPEN)
    assert.equal(points.length, 5)
    for (const { x, y } of points) assert.ok(x > 20 && x < 620 && y > 20 && y < 240, `${corner} ${x},${y}`)
  }
  const [first] = arcPoints(1, 'top-left', OPEN)
  // One alone sits on the diagonal, 150 from a centre 50 in and 4 up.
  assert.ok(Math.abs(first.x - (50 + 150 * Math.SQRT1_2)) < 1e-9)
  assert.ok(Math.abs(first.y - (46 + 150 * Math.SQRT1_2)) < 1e-9)
  assert.deepEqual(homeCentre('top-left', OPEN), { x: 80, y: 76 })
  assert.deepEqual(homeCentre('bottom-right', OPEN), { x: 560, y: 176 })
})

test('two swapping faces cross on their curves and arrive', () => {
  const from = { x: 0, y: 0 }
  const to = { x: 100, y: 0 }
  assert.deepEqual(swapPoint(0, from, to), from)
  assert.deepEqual(swapPoint(1, from, to), to)
  assert.equal(swapPoint(0.5, from, to).y, -swapPoint(0.5, to, from).y)
  assert.notEqual(swapPoint(0.5, from, to).y, 0)
})

test('the one leaving the corner takes the place of the one arriving', () => {
  assert.deepEqual(swapOrder(['a', 'b', 'c'], 'b', 'home'), ['a', 'home', 'c'])
})

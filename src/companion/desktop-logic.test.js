import assert from 'node:assert/strict'
import test from 'node:test'
import {
  agentActive, isOverBody, layerDragTopLeft, lookAt, pointerDistance, shouldSleep, windowDragTopLeft,
} from './desktop-logic.js'

test('asleep only past 120 s with the pointer 150 px away, or in quiet', () => {
  const at = (sinceActive, distance, extra) => shouldSleep({ sinceActive, distance, ...extra })
  assert.equal(at(120, 300), false)
  assert.equal(at(120.001, 150), true)
  assert.equal(at(200, 149), false)
  assert.equal(at(0, 0, { quiet: true }), true)
  assert.equal(at(500, 500, { dragging: true, quiet: true }), false)
})

test('work and dancing keep it awake', () => {
  assert.equal(agentActive('running'), true)
  assert.equal(agentActive('idle'), false)
  assert.equal(agentActive('asleep'), false)
  assert.equal(agentActive('idle', { dancing: true }), true)
  assert.equal(agentActive('idle', { dancing: true, quiet: true }), false)
})

test('only the round body takes the pointer', () => {
  assert.equal(isOverBody(60, 60), true)
  assert.equal(isOverBody(88.3, 60), true)
  assert.equal(isOverBody(89.3, 60), false)
  assert.equal(isOverBody(0, 0), false)
})

test('gaze, distance and both drag styles', () => {
  const look = lookAt({ x: 100, y: 100 }, { x: 360, y: -100 })
  assert.equal(look.x, Math.tanh(1))
  assert.equal(look.y, Math.tanh(1))
  assert.equal(pointerDistance({ poll: true, cursor: { x: 210, y: 60 } }), 150)
  assert.equal(pointerDistance({ poll: true }), Number.POSITIVE_INFINITY)
  assert.equal(pointerDistance({ poll: false, sincePointerMs: 3999 }), 0)
  assert.equal(pointerDistance({ poll: false, sincePointerMs: 4000 }), Number.POSITIVE_INFINITY)
  const origin = { x: 500, y: 300 }
  const grab = { x: 60, y: 62 }
  assert.deepEqual(layerDragTopLeft(origin, { x: 70, y: 62 }, grab, false), { x: 510, y: 300 })
  assert.deepEqual(layerDragTopLeft(origin, { x: 900, y: 462 }, grab, true), { x: 840, y: 400 })
  assert.deepEqual(windowDragTopLeft({ x: 1000, y: 600 }, { x: 520, y: 310 }, { x: 500, y: 300 }, 2), { x: 1040, y: 620 })
})

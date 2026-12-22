import assert from 'node:assert/strict'
import test from 'node:test'
import { BPM, danceTransform, desktopDances, islandDances, stepDanceLevel } from './dance.js'
import { CompanionEngine } from './engine.js'

test('the island dances while compact, or on the overview with the music in front', () => {
  const open = { playing: true, compact: false, view: 'overview', glanceInFront: true }
  assert.equal(islandDances(open), true)
  assert.equal(islandDances({ ...open, compact: true, view: 'chat', glanceInFront: false }), true)
  assert.equal(islandDances({ ...open, view: 'chat' }), false)
  assert.equal(islandDances({ ...open, glanceInFront: false }), false)
  assert.equal(islandDances({ ...open, compact: true, playing: false }), false)
})

test('a small face dances only in a dance state', () => {
  for (const state of ['idle', 'running', 'thinking', 'searching', 'finished']) {
    assert.equal(desktopDances({ playing: true, state }), true, state)
    assert.equal(desktopDances({ playing: false, state }), false, state)
  }
  for (const state of ['asleep', 'approval', 'question', 'failed', 'limited', 'dizzy']) {
    assert.equal(desktopDances({ playing: true, state }), false, state)
  }
})

test('the dance fades in over 0.3 s and out over 0.5 s', () => {
  assert.equal(stepDanceLevel(0, true, 0.15), 0.5)
  assert.equal(stepDanceLevel(0, true, 1), 1)
  assert.equal(stepDanceLevel(1, false, 0.25), 0.5)
  assert.equal(stepDanceLevel(1, true, 1), 1)
})

test('at level 0 it stands still; on the beat it lands squashed', () => {
  const still = danceTransform(0.3, 0, 30)
  assert.ok(Object.is(still.dy, -0) || still.dy === 0)
  assert.equal(still.sx, 1)
  const landed = danceTransform(60 / BPM, 1, 30)
  assert.ok(Math.abs(landed.dy) < 1e-9)
  assert.ok(Math.abs(landed.sy - 0.94) < 1e-9)
})

test('a mini dances while asked, and never under reduced motion', () => {
  const mini = new CompanionEngine({ mini: true, clock: () => 0, random: () => 0.5 })
  mini.setDancing(true)
  assert.equal(mini.isDancing, true)
  mini.setReduced(true)
  mini.setDancing(false)
  mini.setDancing(true)
  assert.equal(mini.isDancing, false)
})

import assert from 'node:assert/strict'
import test from 'node:test'
import { createAmbientLoop, frameDue, frameInterval, onScreen, shouldAnimate } from './ambient-loop.js'

test('nothing on screen, nothing drawn', () => {
  assert.equal(shouldAnimate(1, 'visible', true), true)
  assert.equal(shouldAnimate(0, 'visible', true), false)
  assert.equal(shouldAnimate(1, 'hidden', true), false)
  assert.equal(shouldAnimate(1, 'visible', false), false)
})

test('30 frames focused, 10 behind, with slack', () => {
  assert.equal(frameInterval(true), 1000 / 30)
  assert.equal(frameInterval(false), 100)
  assert.equal(frameDue(130, 100, 1000 / 30), true)
  assert.equal(frameDue(116, 100, 1000 / 30), false)
  const box = { width: 10, height: 10, top: 0, left: 0, bottom: 10, right: 10 }
  assert.equal(onScreen(box, 100, 100), true)
  assert.equal(onScreen({ ...box, bottom: 0 }, 100, 100), false)
  assert.equal(onScreen({ ...box, top: 100 }, 100, 100), false)
})

function rig() {
  const state = { now: 0, visibility: 'visible', frames: [], timers: new Map(), id: 0 }
  const loop = createAmbientLoop({
    visibility: () => state.visibility,
    focused: () => true,
    viewport: () => [100, 100],
    now: () => state.now,
    raf: (fn) => { state.frames = [fn]; return 1 },
    cancelRaf: () => { state.frames = [] },
    setTimer: (fn, ms) => { state.timers.set(++state.id, { fn, ms }); return state.id },
    clearTimer: (id) => state.timers.delete(id),
    watch: () => () => {},
  })
  const frame = (ms) => { state.now += ms; state.frames.shift()?.() }
  return { state, loop, frame }
}

test('a moving item is paced and a long pause is clamped', () => {
  const { state, loop, frame } = rig()
  const steps = []
  const handle = loop.add({ draw: (dt) => steps.push(dt) })
  frame(0)
  frame(16)
  frame(18)
  assert.equal(steps.length, 2)
  frame(5000)
  assert.equal(steps.at(-1), 0.12)
  handle.remove()
  assert.equal(state.frames.length, 0)
  assert.equal(state.timers.size, 0)
})

test('a still item draws once per wake, and nothing draws while hidden', () => {
  const { state, loop, frame } = rig()
  let drawn = 0
  const handle = loop.add({ draw: () => drawn++, still: () => true })
  frame(0)
  frame(100)
  assert.equal(drawn, 1)
  assert.equal(state.frames.length, 0)
  state.visibility = 'hidden'
  handle.wake()
  assert.equal(state.frames.length, 0)
})

test('a starved window is driven by the timer', () => {
  const { state, loop } = rig()
  let drawn = 0
  loop.add({ draw: () => drawn++ })
  const [first] = state.timers.values()
  assert.equal(first.ms, 250)
  state.now = 250
  first.fn()
  assert.equal(drawn, 1)
  assert.equal([...state.timers.values()][0].ms, 33)
})

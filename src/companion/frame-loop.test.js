import assert from 'node:assert/strict'
import test from 'node:test'
import { createFrameLoop } from './frame-loop.js'

function rig({ busy = false, visible = true, wait = null, interval = 0 } = {}) {
  const state = { busy, visible, wait, frames: [], timers: [], drawn: [] }
  const loop = createFrameLoop({
    draw: (dt) => state.drawn.push(dt),
    busy: () => state.busy,
    visible: () => state.visible,
    interval: () => interval,
    nextEventIn: () => state.wait,
    raf: (fn) => state.frames.push(fn),
    cancelRaf: () => {},
    setTimer: (fn, ms) => state.timers.push({ fn, ms }),
    clearTimer: () => {},
  })
  const step = (now) => state.frames.shift()?.(now)
  return { state, loop, step }
}

test('draws once on a wake and stops when nothing moves', () => {
  const { state, loop, step } = rig()
  loop.wake()
  loop.wake()
  assert.equal(state.frames.length, 1)
  step(0)
  assert.equal(state.drawn.length, 1)
  assert.equal(state.frames.length, 0)
})

test('keeps asking while busy and clamps a long step to 50 ms', () => {
  const { state, loop, step } = rig({ busy: true })
  loop.wake()
  step(0)
  step(5000)
  assert.equal(state.drawn[1], 0.05)
  assert.equal(state.frames.length, 1)
})

test('asks for nothing while not visible', () => {
  const { state, loop } = rig({ visible: false })
  loop.wake()
  assert.equal(state.frames.length, 0)
})

test('an idle companion waits on a timer for its next blink', () => {
  const { state, loop, step } = rig({ wait: 2 })
  loop.wake()
  step(0)
  assert.equal(state.timers[0].ms, 2000)
  state.timers[0].fn()
  assert.equal(state.frames.length, 1)
})

test('paced frames skip until the interval has passed', () => {
  const { state, loop, step } = rig({ busy: true, interval: 1000 / 30 })
  loop.wake()
  step(0)
  step(16)
  assert.equal(state.drawn.length, 1)
  step(33)
  assert.equal(state.drawn.length, 2)
})

import assert from 'node:assert/strict'
import test from 'node:test'
import { STEP_MS, createPacer } from './pacer.js'

function clock() {
  const timers = []
  return {
    timers,
    setTimer: (fn, ms) => (timers.push({ fn, ms }), timers.length),
    clearTimer: () => { timers.length = 0 },
    tick() { timers.shift()?.fn() },
  }
}
const steps = (from, to) => Array.from({ length: to - from + 1 }, (_, i) => ({ seq: from + i }))

test('a burst shows one step per transition and queues the newest four', () => {
  const at = clock()
  const shown = []
  const pacer = createPacer({ show: (step) => shown.push(step.seq), ...at })
  pacer.push(steps(1, 1))
  pacer.push(steps(1, 8))
  assert.equal(at.timers[0].ms, STEP_MS)
  for (let i = 0; i < 8; i++) at.tick()
  assert.deepEqual(shown, [1, 5, 6, 7, 8])
  assert.equal(at.timers.length, 0, 'nothing runs once it has caught up')
})

test('numbers past the cap keep advancing, and stop holds the line', () => {
  const at = clock()
  const shown = []
  const pacer = createPacer({ show: (step) => shown.push(step.seq), ...at })
  pacer.push(steps(6, 25))
  for (let i = 0; i < 6; i++) at.tick()
  pacer.push(steps(7, 26))
  assert.equal(shown.at(-1), 26)
  pacer.push(steps(27, 29))
  pacer.stop()
  at.tick()
  assert.equal(shown.at(-1), 26)
})

test('a transcript that got shorter is followed from its new end', () => {
  const at = clock()
  const shown = []
  const pacer = createPacer({ show: (step) => shown.push(step.seq), ...at })
  pacer.push(steps(20, 20))
  at.tick()
  pacer.push(steps(1, 3))
  for (let i = 0; i < 4; i++) at.tick()
  assert.equal(shown.at(-1), 3)
})

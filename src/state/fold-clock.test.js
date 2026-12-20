import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'
import { FOLD_FALLBACK_MS, scheduleFold } from './fold-clock.js'

// A frame clock and a timer the test fires by hand.
function clocks() {
  const frames = new Map()
  const timers = new Map()
  let next = 0
  return {
    frames,
    timers,
    deps: {
      frame: (fn) => {
        next += 1
        frames.set(next, fn)
        return next
      },
      cancelFrame: (id) => frames.delete(id),
      setTimer: (fn, ms) => {
        next += 1
        timers.set(next, { fn, ms })
        return next
      },
      clearTimer: (id) => timers.delete(id),
    },
    fireFrames: () => {
      for (const [id, fn] of [...frames]) {
        frames.delete(id)
        fn()
      }
    },
    fireTimers: () => {
      for (const [id, { fn }] of [...timers]) {
        timers.delete(id)
        fn()
      }
    },
  }
}

test('a window on screen folds on the next frame, once', () => {
  const clock = clocks()
  let folds = 0
  scheduleFold(() => {
    folds += 1
  }, clock.deps)
  clock.fireFrames()
  assert.equal(folds, 1)
  assert.equal(clock.timers.size, 0, 'the fallback is taken off')
  clock.fireTimers()
  assert.equal(folds, 1)
})

test('a hidden window, which has no frames, still folds on the timer', () => {
  // A hidden or minimised webview never runs a frame: the events of every
  // watched chat piled up there until the window was shown again.
  const clock = clocks()
  let folds = 0
  scheduleFold(() => {
    folds += 1
  }, clock.deps)
  assert.equal([...clock.timers.values()][0].ms, FOLD_FALLBACK_MS)
  clock.fireTimers()
  assert.equal(folds, 1)
  assert.equal(clock.frames.size, 0, 'the frame that never came is taken off')
})

test('a cancelled fold runs neither way', () => {
  const clock = clocks()
  let folds = 0
  const cancel = scheduleFold(() => {
    folds += 1
  }, clock.deps)
  cancel()
  clock.fireFrames()
  clock.fireTimers()
  assert.equal(folds, 0)
  assert.equal(clock.frames.size + clock.timers.size, 0)
})

test('the provider folds through it', () => {
  const source = readFileSync(new URL('./console.jsx', import.meta.url), 'utf8')
  assert.match(source, /frameRef\.current = scheduleFold\(flushEvents\)/)
  assert.doesNotMatch(source, /requestAnimationFrame/)
})

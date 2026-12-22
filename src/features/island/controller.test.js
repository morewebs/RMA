import assert from 'node:assert/strict'
import { test } from 'node:test'
import { createIslandController } from './controller.js'
import { fakeClock } from './fake-clock.js'

function island(prefs) {
  const clock = fakeClock()
  const cues = []
  const ctl = createIslandController({ ...clock, play: (name) => cues.push(name) })
  if (prefs) ctl.setPrefs(prefs)
  return { ctl, clock, cues }
}
const point = (ctl, inside) => ctl.pointer(inside)
const open = (i) => { point(i.ctl, true); i.ctl.press() }

test('peeking, opening and folding play their cues', () => {
  const i = island()
  open(i)
  i.ctl.collapse()
  assert.deepEqual(i.cues, ['peek', 'open', 'close'])
  assert.equal(i.ctl.snapshot().state, 'compact')
})

test('the fold button unpins and goes compact', () => {
  const i = island()
  open(i)
  i.ctl.setPinned(true)
  i.ctl.collapse()
  assert.deepEqual([i.ctl.snapshot().state, i.ctl.snapshot().pinned], ['compact', false])
})

test('folding a waiting request for later keeps the compact island pinned', () => {
  const i = island()
  open(i)
  i.ctl.collapse({ requestWaiting: true })
  point(i.ctl, false)
  i.clock.advance(600_000)
  assert.deepEqual([i.ctl.snapshot().state, i.ctl.snapshot().pinned], ['compact', true])
})

test('pinned never folds; unpinning with the pointer outside starts the countdown', () => {
  const i = island()
  open(i)
  i.ctl.setPinned(true)
  point(i.ctl, false)
  i.clock.advance(600_000)
  assert.equal(i.ctl.snapshot().state, 'open')
  assert.equal(i.ctl.snapshot().autoFoldDueAt, null)
  i.ctl.setPinned(false)
  assert.equal(i.ctl.snapshot().autoFoldDueAt, i.clock.now() + 15_000)
})

test('unpinning with the pointer on the island starts nothing', () => {
  const i = island()
  open(i)
  i.ctl.setPinned(true)
  i.ctl.setPinned(false)
  assert.equal(i.ctl.snapshot().autoFoldDueAt, null)
})

test('a fold made while the pointer is elsewhere counts it as gone', () => {
  const i = island()
  i.ctl.reveal()
  i.ctl.press()
  assert.equal(i.ctl.snapshot().autoFoldDueAt, i.clock.now() + 15_000)
})

test('the pointer is reported once per crossing', () => {
  const i = island()
  open(i)
  point(i.ctl, false)
  i.clock.advance(10_000)
  point(i.ctl, false)
  i.clock.advance(5_000)
  assert.equal(i.ctl.snapshot().state, 'compact')
})

test('preferences set the delays and open on hover', () => {
  const i = island({ openOnHover: true, autoFoldSeconds: 30, foldAwayMinutes: 1 })
  point(i.ctl, true)
  i.clock.advance(500)
  assert.equal(i.ctl.snapshot().state, 'open')
  i.ctl.press()
  point(i.ctl, false)
  assert.equal(i.ctl.snapshot().autoFoldDueAt, i.clock.now() + 30_000)
  i.clock.advance(90_000)
  assert.equal(i.ctl.snapshot().state, 'folded')
})

test('subscribers hear every change', () => {
  const i = island()
  let beats = 0
  const stop = i.ctl.subscribe(() => { beats += 1 })
  i.ctl.reveal()
  stop()
  i.ctl.press()
  assert.equal(beats > 0, true)
  const after = beats
  i.ctl.collapse()
  assert.equal(beats, after)
})

test('a pointer that only crosses the folded island does not leave it opening on hover', () => {
  const i = island({ openOnHover: true })
  i.ctl.wake()
  // The first report after the window has grown: the pointer has moved on.
  point(i.ctl, false)
  i.clock.advance(1000)
  assert.equal(i.ctl.snapshot().state, 'compact')
})

test('a pointer resting where it woke the island keeps it on screen', () => {
  const i = island()
  i.ctl.wake()
  i.clock.advance(600_000)
  assert.equal(i.ctl.snapshot().state, 'compact')
  point(i.ctl, false)
  i.clock.advance(180_000)
  assert.equal(i.ctl.snapshot().state, 'folded')
})

test('quiet hours silence the island, and only the sound', () => {
  const clock = fakeClock()
  const cues = []
  let quiet = true
  const ctl = createIslandController({ ...clock, play: (name) => cues.push(name), hushed: () => quiet })
  ctl.reveal()
  ctl.press()
  assert.deepEqual([ctl.snapshot().state, cues], ['open', []])
  quiet = false
  ctl.collapse()
  assert.deepEqual(cues, ['close'])
})

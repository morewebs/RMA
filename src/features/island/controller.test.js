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

test('a request opens the island from any state, pinned, and the pointer leaving never folds it', () => {
  const i = island()
  i.ctl.alert()
  assert.deepEqual([i.ctl.snapshot().state, i.ctl.snapshot().pinned], ['open', true])
  point(i.ctl, true)
  point(i.ctl, false)
  i.clock.advance(600_000)
  assert.equal(i.ctl.snapshot().state, 'open')
})

test('folded for later it stays compact and pinned, and opening shows it again', () => {
  const i = island()
  i.ctl.alert()
  i.ctl.collapse({ requestWaiting: true })
  i.clock.advance(600_000)
  assert.deepEqual([i.ctl.snapshot().state, i.ctl.snapshot().pinned], ['compact', true])
  open(i)
  assert.deepEqual([i.ctl.snapshot().state, i.ctl.snapshot().pinned], ['open', true])
})

test('an answered request unpins and starts the countdown only with the pointer outside', () => {
  const i = island()
  i.ctl.alert()
  i.ctl.endAlert()
  assert.equal(i.ctl.snapshot().pinned, false)
  i.clock.advance(15_000)
  assert.equal(i.ctl.snapshot().state, 'compact')

  const inside = island()
  inside.ctl.alert()
  point(inside.ctl, true)
  inside.ctl.endAlert()
  inside.clock.advance(600_000)
  assert.equal(inside.ctl.snapshot().state, 'open')
})

test('a request settled while folded for later lets the compact island fold away', () => {
  const i = island()
  i.ctl.alert()
  i.ctl.collapse({ requestWaiting: true })
  i.ctl.endAlert()
  i.clock.advance(180_000)
  assert.equal(i.ctl.snapshot().state, 'folded')
})

test('the open-island shortcut opens from anywhere and folds when open', () => {
  const i = island()
  assert.equal(i.ctl.toggle(), true)
  assert.equal(i.ctl.snapshot().state, 'open')
  assert.equal(i.ctl.toggle(), false)
  assert.equal(i.ctl.snapshot().state, 'compact')
})

test('while a request waits, nothing unpins or folds it away', () => {
  const i = island()
  i.ctl.alert()
  i.ctl.setPinned(false)
  assert.equal(i.ctl.snapshot().pinned, true)
  // The fold button from another page is a fold for later, not a dismissal.
  i.ctl.collapse()
  assert.deepEqual([i.ctl.snapshot().state, i.ctl.snapshot().pinned], ['compact', true])
  i.clock.advance(600_000)
  assert.equal(i.ctl.snapshot().state, 'compact')
  i.ctl.endAlert()
  i.clock.advance(600_000)
  assert.equal(i.ctl.snapshot().state, 'folded')
})

test('a system dialog holds the island open, and lets it go after', () => {
  const i = island()
  i.ctl.reveal()
  i.ctl.press()
  i.ctl.holdOpen(true)
  point(i.ctl, false)
  i.clock.advance(600_000)
  assert.equal(i.ctl.snapshot().state, 'open')
  i.ctl.holdOpen(false)
  i.clock.advance(15_000)
  assert.equal(i.ctl.snapshot().state, 'compact')
})

test('typing starts the countdown again', () => {
  const i = island()
  i.ctl.reveal()
  i.ctl.press()
  point(i.ctl, false)
  i.clock.advance(10_000)
  i.ctl.touch()
  i.clock.advance(10_000)
  assert.equal(i.ctl.snapshot().state, 'open')
  i.clock.advance(5_000)
  assert.equal(i.ctl.snapshot().state, 'compact')
})

test('folding by hand ends a hold, so the next one is heard', () => {
  const i = island()
  i.ctl.holdOpen(true)
  i.ctl.collapse()
  assert.equal(i.ctl.snapshot().state, 'compact')
  i.ctl.holdOpen(true)
  assert.equal(i.ctl.snapshot().state, 'open')
})

test('the New chat shortcut opens a folded island, and leaves an open one open', () => {
  const i = island()
  i.ctl.openNow()
  assert.equal(i.ctl.snapshot().state, 'open')
  assert.notEqual(i.ctl.snapshot().autoFoldDueAt, null)
  i.ctl.openNow()
  assert.equal(i.ctl.snapshot().state, 'open')
})

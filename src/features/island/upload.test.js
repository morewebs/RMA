import assert from 'node:assert/strict'
import { test } from 'node:test'
import { CHOOSE_AT, DONE_AT, dropError, dropTargetAt, dropTargets, sequenceAt, uploadCurve } from './upload.js'

test('the bar is quick to 60 percent, unhurried, then a last push', () => {
  assert.equal(uploadCurve(0), 0)
  assert.equal(uploadCurve(1), 1)
  assert.ok(Math.abs(uploadCurve(0.4) - 0.6) < 1e-9)
  assert.ok(Math.abs(uploadCurve(0.85) - 0.92) < 1e-9)
})

test('the file is taken for 1.3 s, fills for 2.4 s and is ready a second later', () => {
  assert.deepEqual(sequenceAt(1000), { progress: 0, tens: 0, done: false, choose: false })
  assert.equal(sequenceAt(DONE_AT - 1).done, false)
  assert.deepEqual([DONE_AT, CHOOSE_AT], [3700, 4700])
  const full = sequenceAt(DONE_AT)
  assert.deepEqual([full.progress, full.done, full.choose, full.tens], [1, true, false, 10])
  assert.equal(sequenceAt(CHOOSE_AT).choose, true)
})

test('up to three App chats are offered, in island order', () => {
  const slot = (id, chat = { id: `${id}-chat` }) => ({ id, chat })
  const slots = [slot('app:claude'), slot('app:codex', null), slot('app:opencode', { id: 'x', outside: true }), slot('bot:a'), slot('app:grok'), slot('app:pi'), slot('app:agy')]
  assert.deepEqual(dropTargets(slots).map((s) => s.id), ['app:claude', 'app:grok', 'app:pi'])
})

test('a target is hit with 4 px of slack', () => {
  const rects = [{ x: 100, y: 40, w: 150, h: 22 }, { x: 100, y: 67, w: 150, h: 22 }]
  assert.equal(dropTargetAt({ x: 96, y: 36 }, rects), 0)
  assert.equal(dropTargetAt({ x: 95, y: 36 }, rects), null)
  assert.equal(dropTargetAt({ x: 254, y: 93 }, rects), 1)
})

test('each refusal from the shell has its own words', () => {
  assert.equal(dropError('folder'), "Folders can't be dropped yet.")
  assert.equal(dropError('too-large'), 'This file is over 10 MB. Choose a smaller one.')
  assert.equal(dropError('anything else'), 'That file could not be added.')
})

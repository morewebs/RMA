import assert from 'node:assert/strict'
import test from 'node:test'
import { awayMinutes, initialStrip, stripMode, stripReducer } from './strip-state.js'
import { stripWindowWanted } from './surface.js'

const run = (...actions) => actions.reduce(stripReducer, initialStrip)
const ask = (...requests) => ({ type: 'requests', requests })

test('the strip is wanted only when on, on a desktop, without the island', () => {
  assert.equal(stripWindowWanted(), false)
  assert.equal(stripWindowWanted({ stripOn: true, desktop: true }), true)
  assert.equal(stripWindowWanted({ stripOn: true, desktop: true, islandOn: true }), false)
  assert.equal(stripWindowWanted({ stripOn: true, desktop: false }), false)
})

test('a request opens the card, Later folds it and it stays', () => {
  assert.equal(stripMode(initialStrip), 'hidden')
  assert.equal(stripMode(run(ask('d1'))), 'card')
  const folded = run(ask('d1'), { type: 'later' })
  assert.equal(stripMode(folded), 'compact')
  assert.deepEqual(folded.requests, ['d1'])
  assert.equal(stripMode(stripReducer(folded, ask('d1', 'd2'))), 'compact')
  assert.equal(stripMode(stripReducer(folded, ask('d2'))), 'card')
  assert.equal(stripReducer(folded, { type: 'open' }).requests[0], 'd1')
  assert.equal(stripMode(run(ask('d1'), { type: 'close' })), 'compact')
})

test('a finish never covers a request', () => {
  assert.equal(run(ask('d1'), { type: 'done', card: 'x' }).done, null)
  assert.equal(stripMode(run({ type: 'done', card: 'x' })), 'card')
  assert.equal(run({ type: 'done', card: 'x' }, ask('d1')).done, null)
})

test('away hides the bar unless something waits, and input brings it back', () => {
  const away = { type: 'idle', ms: 180_000 }
  assert.equal(stripMode(run({ type: 'running', count: 1 }, away)), 'hidden')
  assert.equal(stripMode(run({ type: 'running', count: 1 }, away, { type: 'input' })), 'compact')
  assert.equal(stripMode(run(away, ask('d1'))), 'card')
  assert.equal(stripMode(run(ask('d1'), { type: 'later' }, away)), 'compact')
  assert.equal(stripMode(run({ type: 'running', count: 1 }, { type: 'idle', ms: 179_000 })), 'compact')
})

test('the away time is a whole number of minutes, at least one', () => {
  assert.equal(awayMinutes(0), 1)
  assert.equal(awayMinutes(7.8), 7)
  assert.equal(awayMinutes(999), 120)
  assert.equal(awayMinutes('x'), 3)
})

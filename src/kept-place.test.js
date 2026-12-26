import assert from 'node:assert/strict'
import test from 'node:test'
import { createKeptPlaces } from './kept-place.js'
import { openingChoices } from './new-chat-opening.js'

const box = (value = null) => {
  let held = value
  return { getItem: () => held, setItem: (_, next) => { held = next } }
}

test('an empty pane opens again in its own project after a reload', () => {
  const storage = box()
  const before = createKeptPlaces(() => storage)
  before.keep('new', { target: null, projectId: 'rma', workspace: null })
  before.keep('new:p2', { target: null, projectId: 'website', workspace: null })
  const after = createKeptPlaces(() => storage)
  assert.equal(openingChoices({ origin: after.read('new:p2') }).projectId, 'website')
  assert.equal(openingChoices({ origin: after.read('new') }).projectId, 'rma')
})

test('a pane that was closed leaves nothing for the next one', () => {
  const places = createKeptPlaces(() => box())
  assert.equal(places.read('new'), null)
  const storage = box()
  const kept = createKeptPlaces(() => storage)
  kept.keep('new', { target: 'studio', projectId: 'rma', workspace: null })
  kept.keep('new:p2', { target: null, projectId: 'website', workspace: null })
  kept.drop('new:p2')
  assert.equal(kept.read('new:p2'), null)
  assert.equal(kept.read('new').target, 'studio')
})

test('damaged or missing storage opens a plain page', () => {
  for (const value of ['nope{', '[]', '3', '{"new":7}']) assert.equal(createKeptPlaces(() => box(value)).read('new'), null, value)
  const blocked = createKeptPlaces(() => { throw new Error('blocked') })
  assert.equal(blocked.read('new'), null)
  blocked.keep('new', {})
})

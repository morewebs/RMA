import assert from 'node:assert/strict'
import test from 'node:test'
import { createReveal } from './reveal.js'

test('a request is applied once and does not linger for the next mount', () => {
  const reveal = createReveal()
  reveal.open('s1')
  const asked = reveal.read()
  assert.deepEqual(asked, { id: 's1', open: true })
  reveal.done(asked)
  assert.equal(reveal.read(), null, 'a card mounted later opens nothing')
})

test('toggle closes a change that is on screen open, and opens one that is not', () => {
  const reveal = createReveal()
  const hide = reveal.shown('s1')
  reveal.toggle('s1')
  assert.deepEqual(reveal.read(), { id: 's1', open: false })
  hide()
  reveal.toggle('s1')
  assert.deepEqual(reveal.read(), { id: 's1', open: true }, 'closed by hand, so the key opens it again')
})

test('a step with several cards stays open until the last one closes', () => {
  const reveal = createReveal()
  const first = reveal.shown('s1')
  reveal.shown('s1')
  first()
  reveal.toggle('s1')
  assert.equal(reveal.read().open, false)
})

test('asking again for the same step is a new request', () => {
  const reveal = createReveal()
  let told = 0
  reveal.subscribe(() => { told += 1 })
  reveal.open('s1')
  const first = reveal.read()
  reveal.open('s1')
  assert.notEqual(reveal.read(), first)
  reveal.done(first)
  assert.ok(reveal.read(), 'an old card cannot drop a newer request')
  assert.equal(told, 2)
})

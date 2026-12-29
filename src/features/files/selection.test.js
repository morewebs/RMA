import assert from 'node:assert/strict'
import test from 'node:test'
import { NOTHING, all, extend, only, rowForKey, settle, toggle } from './selection.js'

const order = ['a', 'b', 'c', 'd', 'e']

test('a range grows and shrinks from where it began', () => {
  const first = only('b')
  assert.deepEqual(extend(first, order, 'd'), { names: ['b', 'c', 'd'], at: 'd', from: 'b' })
  assert.deepEqual(extend(extend(first, order, 'd'), order, 'a').names, ['a', 'b'])
  assert.deepEqual(extend(NOTHING, order, 'c').names, ['c'])
})

test('one more is added, and taken away again', () => {
  const two = toggle(only('a'), 'c')
  assert.deepEqual(two.names, ['a', 'c'])
  assert.deepEqual(toggle(two, 'a'), { names: ['c'], at: 'a', from: 'a' })
  assert.deepEqual(all(order, NOTHING), { names: order, at: 'a', from: 'a' })
})

test('keys walk a list, and a grid across', () => {
  assert.equal(rowForKey('ArrowDown', order, null), 'a')
  assert.equal(rowForKey('ArrowUp', order, null), 'e')
  assert.equal(rowForKey('ArrowDown', order, 'e'), 'e')
  assert.equal(rowForKey('ArrowDown', order, 'a', 10, 3), 'd')
  assert.equal(rowForKey('ArrowRight', order, 'a', 10, 3), 'b')
  assert.equal(rowForKey('ArrowRight', order, 'a'), null)
  assert.equal(rowForKey('End', order, 'a'), 'e')
  assert.equal(rowForKey('ArrowDown', [], null), null)
})

test('what is gone from the folder leaves the choice', () => {
  const chosen = { names: ['a', 'c'], at: 'c', from: 'a' }
  assert.equal(settle(chosen, order), chosen)
  assert.deepEqual(settle(chosen, ['a', 'b']), { names: ['a'], at: null, from: 'a' })
})

import assert from 'node:assert/strict'
import test from 'node:test'
import { createGuard, pendingDecision, requestText } from './door.js'

test('the guard stays closed for 600 ms and starts again for a new request', () => {
  let now = 1000
  const guard = createGuard(() => now)
  guard.show('a')
  now = 1599
  assert.equal(guard.open('a'), false)
  now = 1600
  assert.equal(guard.open('a'), true)
  guard.show('b')
  assert.equal(guard.open('b'), false)
  assert.equal(guard.open('a'), false)
  now = 2200
  guard.show('b')
  assert.equal(guard.open('b'), true)
})

test('the named request, else the oldest pending one', () => {
  const list = [
    { id: 'x', state: 'answered', created_at: 1 },
    { id: 'b', state: 'pending', created_at: 3 },
    { id: 'a', state: 'pending', created_at: 2 },
  ]
  assert.equal(pendingDecision(list, 'b').id, 'b')
  assert.equal(pendingDecision(list, 'x').id, 'a')
  assert.equal(pendingDecision([], 'x'), null)
})

test('the whole command is shown', () => {
  const long = `echo ${'x'.repeat(2000)}`
  assert.equal(requestText({ harness_request: { input: { command: long } } }), long)
  assert.equal(requestText({ tool_name: 'Edit' }), 'Edit')
})

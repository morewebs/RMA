import assert from 'node:assert/strict'
import test from 'node:test'
import { choiceOrder, createGuard, doorChoices, loadedFor, pendingDecision, requestText } from './door.js'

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

test('a command beside the tool name is read too, and Allow sits on the right', () => {
  assert.equal(requestText({ harness_request: { command: 'npm test' }, tool_name: 'commandExecution' }), 'npm test')
  assert.deepEqual(choiceOrder([{ id: 'allow' }, { id: 'always' }, { id: 'deny' }]).map((o) => o.id), ['deny', 'always', 'allow'])
})

test('what was loaded for an earlier request is never shown for the next one', () => {
  const loaded = { chat: 'c', request: 'a', decision: { id: 'a' }, error: null }
  assert.equal(loadedFor(loaded, 'c', 'a'), loaded)
  assert.equal(loadedFor(loaded, 'c', 'b'), null)
  assert.equal(loadedFor(loaded, 'd', 'a'), null)
})

test('a request that reads a secret can be refused at the door but not allowed', () => {
  const options = [{ id: 'allow', label: 'Allow' }, { id: 'always', label: 'Always' }, { id: 'deny', label: 'Deny' }]
  const read = (input) => ({ options, harness_request: { tool_name: 'Read', input } })
  assert.deepEqual(doorChoices(read({ file_path: 'src/.env' })), { secret: '.env', options: [options[2]] })
  assert.deepEqual(doorChoices(read({ file_path: 'src/app.js' })), { secret: null, options: [options[2], options[1], options[0]] })
  assert.deepEqual(doorChoices(null), { secret: null, options: [] })
})

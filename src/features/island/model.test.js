import assert from 'node:assert/strict'
import { test } from 'node:test'
import { decisionItem, requestOf, slotName } from './model.js'

const chat = (id, since) => ({ id, attention: since == null ? null : { id: `d-${id}`, since } })

test('the card stays with its request until it is gone, then the oldest takes it', () => {
  const first = requestOf([chat('b', 5), chat('a', 9)], null)
  assert.deepEqual([first.chat.id, first.others], ['b', 1])
  assert.equal(requestOf([chat('b', 5), chat('c', 1)], first.key).chat.id, 'b')
  assert.equal(requestOf([chat('b', null), chat('c', 7), chat('a', 9)], first.key).chat.id, 'c')
  assert.equal(requestOf([chat('b', null)], first.key), null)
})

test('the card reads the oldest blocking decision', () => {
  const decision = (id, at, extra = {}) => ({ id, kind: 'approval', state: 'pending', created_at: at, options: [{ id: 'allow', label: 'Allow' }], harness_request: {}, ...extra })
  const item = decisionItem('c', [decision('late', 5), decision('side', 1, { harness_request: { openremote_nonblocking_question: true } }), decision('first', 2)])
  assert.deepEqual([item.kind, item.id, item.pending, item.options[0].label], ['decision', 'first', true, 'Allow'])
  assert.equal(decisionItem('c', []), null)
})

test('a command sent as bare request fields is still on the card', () => {
  const [decision] = [{ id: 'x', kind: 'approval', state: 'pending', created_at: 1, tool_name: 'commandExecution', options: [], harness_request: { command: 'npm test', itemId: 'call-1' } }]
  assert.deepEqual(decisionItem('c', [decision]).input, { command: 'npm test' })
  assert.equal(decisionItem('c', [{ ...decision, harness_request: { itemId: 'call-1' } }]).input, null)
})

test('an App slot is named for the App and a Bot slot for the Bot', () => {
  assert.equal(slotName('app:claude', []), 'Claude Code')
  assert.equal(slotName('bot:7', [{ id: '7', name: 'Scout' }]), 'Scout')
})

const pendingOf = (harness_request, extra = {}) => ({ id: 'x', kind: 'approval', state: 'pending', created_at: 1, options: [], harness_request, ...extra })

test('the count of waiting requests includes a chat’s own queue', () => {
  const two = { id: 'a', attention: { id: 'd1', since: 1, count: 3 } }
  assert.equal(requestOf([two, chat('b', 5)], null).others, 3)
})

test('the card reads the decision the list names', () => {
  const list = [pendingOf({}, { id: 'old', created_at: 1 }), pendingOf({}, { id: 'named', created_at: 2 })]
  assert.equal(decisionItem('c', list, 'named').id, 'named')
  assert.equal(decisionItem('c', list, 'settled').id, 'old')
})

test('what other Apps ask to run is on the card', () => {
  const acp = pendingOf({ method: 'session/request_permission', params: { toolCall: { rawInput: { command: 'rm -rf build' } } } })
  assert.deepEqual(decisionItem('c', [acp]).input, { command: 'rm -rf build' })
  const edit = pendingOf({ params: { toolCall: { rawInput: { path: 'src/a.js' } } } })
  assert.deepEqual(decisionItem('c', [edit]).input, { path: 'src/a.js' })
  const opencode = pendingOf({ action: 'bash', resources: ['git push'] })
  assert.deepEqual(decisionItem('c', [opencode]).input, { resources: ['git push'] })
  const pi = pendingOf({ type: 'extension_ui_request', method: 'confirm', message: 'Delete the folder?' })
  assert.equal(decisionItem('c', [pi]).input, 'Delete the folder?')
})

import assert from 'node:assert/strict'
import test from 'node:test'
import { companionState, focusState } from './mood.js'

const chat = (status) => ({ status })

test('the first matching branch wins', () => {
  assert.equal(companionState({ override: 'dizzy', attention: { kind: 'approval' } }), 'dizzy')
  assert.equal(companionState({ attention: { kind: 'approval' }, chat: chat('failed') }), 'approval')
  assert.equal(companionState({ attention: { kind: 'request' } }), 'approval')
  assert.equal(companionState({ attention: { kind: 'question' } }), 'question')
  assert.equal(companionState({ chat: chat('failed'), limited: true }), 'failed')
  assert.equal(companionState({ chat: chat('working'), limited: true }), 'limited')
  assert.equal(companionState({ chat: chat('starting') }), 'thinking')
  assert.equal(companionState({ chat: chat('stopped') }), 'idle')
  assert.equal(companionState(), 'idle')
})

test('either vocabulary reads the same, and the step narrows a working chat', () => {
  assert.equal(companionState({ chat: chat('running') }), 'running')
  assert.equal(companionState({ chat: chat('working'), step: null }), 'thinking')
  assert.equal(companionState({ chat: chat('working'), step: { tool: 'WebSearch' } }), 'searching')
  assert.equal(companionState({ chat: chat('working'), step: { tool: 'Bash' } }), 'running')
})

test('the finished moment lasts 5.2 s', () => {
  const at = 1000
  assert.equal(companionState({ finishedAt: at, now: at + 5199 }), 'finished')
  assert.equal(companionState({ finishedAt: at, now: at + 5200 }), 'idle')
})

test('the focused chat is shown, else the first, else idle', () => {
  const rows = [{ id: 'a', status: 'idle' }, { id: 'b', status: 'working' }]
  assert.equal(focusState(rows, 'b'), 'running')
  assert.equal(focusState(rows, 'gone'), 'idle')
  assert.equal(focusState([], 'b'), 'idle')
})

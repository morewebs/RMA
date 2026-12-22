import assert from 'node:assert/strict'
import test from 'node:test'
import { spokenChat, spokenRequest } from './spoken.js'

test('a chat reads as one sentence, its line only when it adds something', () => {
  const row = { title: 'fix-login', harness: 'claude', status: 'waiting', attention: { kind: 'approval' } }
  assert.equal(spokenChat(row, 'Running npm test'), 'fix-login, Claude Code, waiting for your approval. Running npm test')
  assert.equal(spokenChat({ title: 'a', status: 'running' }, 'Working'), 'a, working')
  assert.equal(spokenChat({ title: '', harness: 'codex', status: 'idle' }), 'Codex, idle')
})

test('a request says who wants what', () => {
  const decision = { tool_name: 'Bash', harness_request: { input: { command: 'npm test' } } }
  assert.equal(spokenRequest({ kind: 'approval', title: 'fix-login', harness: 'claude', decision }),
    'Approval needed: Claude Code in fix-login wants to run npm test')
  assert.equal(spokenRequest({ kind: 'approval', harness: 'claude' }), 'Approval needed: Claude Code wants your OK')
  assert.equal(spokenRequest({ kind: 'question', title: 't', harness: 'claude' }), 'Question: Claude Code in t asks you something')
})

test('a row keeps what it shows beside its name, and a plain wait is not an approval', () => {
  assert.equal(spokenChat({ title: 'a', status: 'waiting', attention: { kind: 'request' } }), 'a, waiting for you')
  assert.equal(
    spokenChat({ title: 'a', status: 'waiting', attention: { kind: 'approval' } }, 'Run the build', ['1 more request', '', 'Studio PC']),
    'a, waiting for your approval. Run the build. 1 more request, Studio PC',
  )
  assert.equal(spokenChat({ title: 'a', status: 'idle' }, '', ['pinned']), 'a, idle. pinned')
})

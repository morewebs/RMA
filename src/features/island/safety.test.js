import assert from 'node:assert/strict'
import { test } from 'node:test'
import { GUARD_MS, answerable, armed, askedText, readFirst } from './safety.js'

test('a card takes no answer for 600 ms after it appears', () => {
  assert.equal(GUARD_MS, 600)
  assert.equal(armed(null, 10_000), false)
  assert.equal(armed(1000, 1599), false)
  assert.equal(armed(1000, 1600), true)
})

test('nothing is allowed from the island that the card cannot show', () => {
  const ask = (input, toolName = 'Bash') => answerable({ input, toolName })
  assert.equal(ask({ command: 'npm test' }), true)
  assert.equal(ask({ file_path: 'a.js', content: 'x' }, 'Write'), true)
  assert.equal(ask('Delete the folder?', 'confirm'), true)
  assert.equal(ask(null), false)
  assert.equal(ask({}), false)
  assert.equal(ask('  '), false)
  assert.equal(ask({ reason: 'needs access', description: 'x' }), false)
  // A change to files the request does not name.
  assert.equal(ask({ reason: 'write', grantRoot: '/repo' }, 'fileChange'), false)
  assert.equal(ask({ files: ['a.js'] }, 'fileChange'), true)
  // A plan is read in the chat, not through a slit.
  assert.equal(ask({ plan: '# Do everything' }, 'ExitPlanMode'), false)
})

test('the question about another machine is shown whole, so it is answered here', () => {
  const request = { openremote_machine: { id: 'm1', name: 'box' }, title: 'Let agents start workers on box?' }
  assert.equal(answerable({ input: null, toolName: null, request }), true)
  assert.equal(answerable({ input: null, toolName: null, request: { title: 'Something else' } }), false)
})

test('a tool that names itself needs no arguments', () => {
  assert.equal(answerable({ input: {}, toolName: 'mcp__openremote__browser_screenshot' }), true)
})

test('the reason it cannot be answered here says what to read', () => {
  assert.equal(readFirst('ExitPlanMode'), 'Open the chat to read the plan.')
  assert.equal(readFirst('fileChange'), 'Open the chat to see what this changes.')
})

test('a request reads as its target first and then the rest, without braces', () => {
  assert.equal(askedText({ content: 'A=1\nB=2\n', file_path: 'C:/p/.env' }), 'C:/p/.env\ncontent: A=1\nB=2')
  assert.equal(askedText({ permissions: { network: true }, reason: 'fetch' }), 'permissions: {"network":true}\nreason: fetch')
  assert.equal(askedText({ resources: ['git push', 'git tag'] }), 'git push, git tag')
  assert.equal(askedText({ replace_all: true, path: 'a.js' }), 'a.js\nreplace_all: true')
  assert.equal(askedText('Delete the folder?'), 'Delete the folder?')
})

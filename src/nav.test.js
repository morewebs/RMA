import test from 'node:test'
import assert from 'node:assert/strict'
import { openStep, pruneNav, reconcileNav } from './nav.js'

const nav = (...history) => ({ history, hIndex: history.length - 1 })

// ---- a session list never undoes a navigation ----

test('a chat opened together with the list that carries it stays open', () => {
  // The first message adds the chat to the list and opens it in one commit.
  // The list's rule runs on the view as it is by then.
  const sent = openStep(nav('new'), 'chat-1')
  assert.equal(reconcileNav(sent, { gone: new Set() }), sent)
  assert.equal(sent.history[sent.hIndex], 'chat-1')
})

test('a step back or forward made together with a list stands too', () => {
  const back = { history: ['new', 'chat-1', 'chat-2'], hIndex: 1 }
  assert.equal(reconcileNav(back, { gone: new Set() }), back)
  assert.deepEqual(reconcileNav(back, { gone: new Set(['chat-2']) }), { history: ['new', 'chat-1'], hIndex: 1 })
})

test('the first list opens the chat the address named, once', () => {
  assert.deepEqual(reconcileNav(nav('new'), { seed: 'chat-1' }), nav('new', 'chat-1'))
  const there = nav('new', 'chat-1')
  assert.equal(reconcileNav(there, { seed: 'chat-1' }), there, 'a reload already stands on it')
})

test('a list that takes the last step away leaves New chat', () => {
  assert.deepEqual(reconcileNav(nav('chat-1'), { gone: new Set(['chat-1']) }), nav('new'))
})

test('opening a view drops the steps ahead of it', () => {
  assert.deepEqual(openStep({ history: ['new', 'chat-1', 'chat-2'], hIndex: 0 }, 'board'), nav('new', 'board'))
})

// ---- pruning the steps whose chat is gone ----

test('nothing known gone leaves the very object, so a beat cannot re-render', () => {
  const a = nav('new', 'chat-1', 'chat-2')
  assert.equal(pruneNav(a, new Set()), a)
  assert.equal(pruneNav(a, new Set(['chat-9'])), a, 'a gone id that is not a step is not a change')
  assert.equal(pruneNav(a, null), a)
})

test('a chat gone from the middle keeps the user where they are', () => {
  // new > chat-1 > chat-2, standing on chat-2. chat-1 is deleted elsewhere:
  // the step goes, and chat-2 stays the current view.
  const pruned = pruneNav({ history: ['new', 'chat-1', 'chat-2'], hIndex: 2 }, new Set(['chat-1']))
  assert.deepEqual(pruned, { history: ['new', 'chat-2'], hIndex: 1 })
})

test('a chat gone under the user falls back to the previous step, not to the top', () => {
  const pruned = pruneNav({ history: ['new', 'chat-1', 'chat-2'], hIndex: 2 }, new Set(['chat-2']))
  assert.deepEqual(pruned, { history: ['new', 'chat-1'], hIndex: 1 }, 'the step before the deleted one')
  // The first step gone while the user is on it: the next remaining one.
  const head = pruneNav({ history: ['chat-1', 'new'], hIndex: 0 }, new Set(['chat-1']))
  assert.deepEqual(head, { history: ['new'], hIndex: 0 })
})

test('every step gone leaves nothing to stand on', () => {
  const pruned = pruneNav({ history: ['chat-1', 'chat-2'], hIndex: 1 }, new Set(['chat-1', 'chat-2']))
  assert.deepEqual(pruned, { history: [], hIndex: 0 })
})

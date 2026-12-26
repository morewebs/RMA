import test from 'node:test'
import assert from 'node:assert/strict'
import { createMadeChats, withLate } from './made-chats.js'
import { vanishedChatIds } from './reducer.js'

const row = (id) => ({ id })
const lateFor = (made, asked) => ({ id }) => made.after(id, asked)

test('a list asked for before a chat was made does not take the chat away', () => {
  const made = createMadeChats()
  const asked = made.now()
  made.add('new')
  const list = withLate([row('old')], [row('new'), row('old')], lateFor(made, asked))
  assert.deepEqual(list, [row('new'), row('old')])
  assert.deepEqual(vanishedChatIds({ new: {}, old: {} }, list, new Set(['new', 'old'])), [], 'so its record and its page stay')
})

test('a list asked for after it decides, so a chat deleted elsewhere goes', () => {
  const made = createMadeChats()
  made.add('new')
  assert.deepEqual(withLate([row('old')], [row('new'), row('old')], lateFor(made, made.now())), [row('old')])
})

test('an old list that answers after a newer one still does not decide', () => {
  const made = createMadeChats()
  const slow = made.now()
  made.add('new')
  const quick = made.now()
  const both = [row('new'), row('old')]
  assert.deepEqual(withLate(both, both, lateFor(made, quick)), both)
  assert.deepEqual(withLate([row('old')], both, lateFor(made, slow)), both)
})

test('a list that already carries the chat is taken as it is', () => {
  const made = createMadeChats()
  const asked = made.now()
  made.add('new')
  const list = [row('new'), row('old')]
  assert.equal(withLate(list, [row('new')], lateFor(made, asked)), list)
})

test('a chat deleted here is not brought back', () => {
  const made = createMadeChats()
  const asked = made.now()
  made.add('new')
  assert.deepEqual(withLate([row('old')], [row('old')], lateFor(made, asked)), [row('old')])
})

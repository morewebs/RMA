import assert from 'node:assert/strict'
import test from 'node:test'
import { createMessageSearch, daemonSource, joinHits, messageWhen, narrowHits, openChatsSource, outsideSource, searchNote } from './message-search.js'

const hit = (message, rank = 0, at = 1, excerpt = ['', 'map', '']) => ({ chat: 'c', message, rank, at, excerpt })
const names = (hits) => hits.map(({ message }) => message).join('')
const settled = async (states) => {
  for (let i = 0; i < 200 && (states.at(-1)?.searching ?? true); i += 1) await new Promise((resolve) => setTimeout(resolve, 5))
  return states.at(-1)
}

test('a row on screen keeps its place when more arrive', () => {
  const shown = joinHits([], [hit('b', 3, 5), hit('a', 1, 1)])
  assert.equal(names(shown), 'ab')
  assert.equal(names(joinHits(shown, [hit('z', 0), hit('a', 1), hit('b', 3)])), 'abz')
  assert.equal(joinHits(shown, [hit('a', 1)]), shown)
  // A full list takes only what matches better than its last row, to a limit.
  const full = joinHits([], Array.from({ length: 20 }, (_, i) => hit(String.fromCharCode(97 + i), 3, 50 - i)))
  assert.equal(names(full), 'abcdefgh')
  assert.equal(names(joinHits(full, [hit('y', 3, 99), hit('z', 0)])), 'abcdefghz')
  // Another source's first answer gets a few in all the same.
  assert.equal(names(joinHits(full, ['v', 'w', 'x', 'y'].map((name) => hit(name, 3, 1)), { late: true })), 'abcdefghvwx')
})

test('rows for the old words stay only while they match the new ones', () => {
  const rows = narrowHits([hit('a', 0, 1, ['a ', 'ma', 'n']), hit('b', 0, 1, ['the ', 'ma', 'p'])], 'map')
  assert.equal(names(rows), 'b')
  assert.deepEqual(rows[0].excerpt, ['the ', 'map', ''])
})

test('an answer for old words never replaces one for the new', async () => {
  const states = []
  const held = {}
  const source = { id: 'x', name: null, search: (typed) => new Promise((resolve) => { held[typed] = (hits) => resolve({ hits, found: hits.length, complete: true, leftOut: 0 }) }) }
  const search = createMessageSearch((state) => states.push(state), { pause: 0, again: 0 })
  const asked = async (typed) => { while (!held[typed]) await new Promise((resolve) => setTimeout(resolve, 1)) }
  search.look('ma', [source])
  await asked('ma')
  search.look('map', [source])
  await asked('map')
  held.map([hit('new')])
  held.ma([hit('old')])
  const last = await settled(states)
  await new Promise((resolve) => setTimeout(resolve, 5))
  assert.equal(names(last.hits), 'new')
  assert.equal(states.at(-1), last)
})

test('it asks again while the daemon reads, and says when it is done', async () => {
  const states = []
  let asks = 0
  const api = { searchMessages: async () => {
    asks += 1
    const messages = ['a', 'b'].slice(0, asks).map((id) => ({ session_id: 'c', message_id: id, at: 1, rank: 0, excerpt: ['', 'map', ''] }))
    return { messages, found: messages.length, complete: asks > 1, left_out: 2 }
  } }
  createMessageSearch((state) => states.push(state), { pause: 0, again: 0 }).look('map', [daemonSource(api)])
  const last = await settled(states)
  assert.equal(names(last.hits), 'ab')
  assert.ok(states.some((state) => state.searching && names(state.hits) === 'a'))
  assert.equal(searchNote({ typed: 'map', state: last }).parts[0].text, 'The 2 oldest chats were not searched.')
})

test('it says what failed, what is offline and what is too old', async () => {
  const text = (note) => note.parts.map((part) => part.text).join('')
  const states = []
  const box = { searchMessages: async () => { throw new Error('no') } }
  const old = { searchMessages: async () => ({ conversations: [] }) }
  createMessageSearch((state) => states.push(state), { pause: 0 })
    .look('map', [daemonSource(box, { id: 'b', name: 'Box' }), daemonSource(old, { id: 'o', name: 'Old one' })])
  const note = searchNote({ typed: 'map', state: await settled(states), offline: ['Laptop'] })
  assert.equal(text(note), 'No answer from Box. Not searched, offline: Laptop. Not searched, needs an RMA update: Old one.')
  assert.equal(note.retry, true)
  // A machine's name is hidden in privacy mode.
  assert.deepEqual(note.parts.filter((part) => part.named).map((part) => part.text), ['Box', 'Laptop', 'Old one'])
  const quiet = { hits: [], found: 0, failed: [], old: [], leftOut: 0 }
  assert.equal(text(searchNote({ typed: 'map', state: quiet })), 'No message matches.')
  assert.equal(text(searchNote({ typed: 'map', state: quiet, elsewhere: ['A', 'B', 'C'] })), 'Local chats on A, B and 1 more were not searched.')
  assert.equal(searchNote({ typed: 'map', state: { ...quiet, searching: true } }).busy, true)
})

test('chats of other Apps join the list, and are counted and fail on their own', async () => {
  const text = (note) => note.parts.map((part) => part.text).join('')
  const row = (id) => ({ session_id: 'mine', message_id: id, at: 1, rank: 0, excerpt: ['', 'map', ''] })
  const api = {
    searchMessages: async () => ({ messages: [row('a')], found: 1, complete: true, left_out: 2 }),
    searchNativeChats: async () => ({ messages: [{ ...row('native-40-0'), chat_id: 'f0' }], found: 1, complete: true, left_out: 1 }),
  }
  const look = (from) => {
    const states = []
    createMessageSearch((state) => states.push(state), { pause: 0, again: 0 }).look('map', [daemonSource(from), outsideSource(from)])
    return settled(states)
  }
  const both = await look(api)
  assert.deepEqual(both.hits.map(({ chat }) => chat).sort(), ['mine', 'native-f0'])
  assert.equal(text(searchNote({ typed: 'map', state: both })), 'The 2 oldest chats were not searched. One chat from another App was not searched.')
  const one = await look({ ...api, searchNativeChats: async () => { throw new Error('no') } })
  const note = searchNote({ typed: 'map', state: one })
  assert.equal(names(one.hits), 'a')
  assert.equal(text(note), 'Chats from other Apps could not be searched. The 2 oldest chats were not searched.')
  assert.equal(note.retry, true)
})

test('a paired window searches the messages it has open and no tool output', async () => {
  const source = openChatsSource(() => ({ one: { updatedAt: 5, timeline: [
    { kind: 'message', role: 'agent', id: 'said', text: 'Check the\nrollout instructions' },
    { kind: 'tool', id: 'tool', text: 'rollout instructions' },
  ] } }))
  const { hits } = await source.search(' ROLLOUT instructions ')
  assert.deepEqual(hits, [{ chat: 'one', message: 'said', at: 5, rank: 0, excerpt: ['Check the ', 'rollout instructions', ''] }])
})

test('a message is dated by the time today, the day this year, and the year before that', () => {
  const now = new Date(2026, 5, 20, 12).getTime()
  assert.match(messageWhen(new Date(2026, 5, 20, 9, 5).getTime(), now, 'en-GB'), /09:05/)
  assert.equal(messageWhen(new Date(2026, 2, 3).getTime(), now, 'en-GB'), '3 Mar')
  assert.equal(messageWhen(new Date(2025, 2, 3).getTime(), now, 'en-GB'), '3 Mar 2025')
  assert.equal(messageWhen(0, now), '')
})

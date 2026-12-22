import assert from 'node:assert/strict'
import test from 'node:test'
import { admitWatched, followRequest, placeInLine, requestLine } from './queue.js'

const session = (id, since, more = {}) => ({
  id, updated_at: since, attention: { id: `d-${id}`, kind: 'approval', since, count: 1 }, ...more,
})

test('the line is oldest first and a rename cannot move it', () => {
  const sessions = [session('b', 20), session('a', 10), { id: 'c', attention: null }]
  assert.deepEqual(requestLine({ sessions }).map((e) => e.chatId), ['a', 'b'])
  sessions[1].updated_at = 99
  assert.deepEqual(requestLine({ sessions }).map((e) => e.decisionId), ['d-a', 'd-b'])
})

test('archived chats and offline machines are not in line', () => {
  const sessions = [session('a', 1), session('b', 2, { executor: 'away' })]
  assert.deepEqual(requestLine({ sessions, archived: new Set(['a']), thisDevice: 'me' }), [])
})

test('the counter counts requests, not chats, and hides for one', () => {
  const line = requestLine({ sessions: [session('a', 1), session('b', 2)] })
  line[0].count = 2
  assert.deepEqual(placeInLine(line, 'b'), { position: 3, total: 3 })
  assert.deepEqual(placeInLine(line, 'a', 1), { position: 2, total: 3 })
  assert.equal(placeInLine(line.slice(1), 'b'), null)
  assert.equal(placeInLine(line, 'z'), null)
})

test('a request takes the focus and gives it back, unless the person moved', () => {
  let state = followRequest({ followed: 'work' }, [{ chatId: 'a' }])
  assert.equal(state.followed, 'a')
  state = followRequest(state, [{ chatId: 'b' }])
  assert.equal(state.followed, 'b')
  assert.equal(followRequest(state, []).followed, 'work')
  assert.equal(followRequest({ ...state, followed: 'mine' }, []).followed, 'mine')
})

test('five watched requests wait, a sixth is handed back', () => {
  assert.equal(admitWatched(4), true)
  assert.equal(admitWatched(5), false)
})

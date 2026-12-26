import test from 'node:test'
import assert from 'node:assert/strict'
import { appendNativeHistory, isNativeChatId, nativeChatIndex, shouldFollowLive } from './native-chats.js'

test('replayed items are idempotent and older pages do not disturb order', () => {
  const first = [{ id: 40, text: 'middle' }, { id: 80, text: 'new' }]
  assert.deepEqual(appendNativeHistory(first, [
    { id: 20, text: 'older' }, { id: 80, text: 'new' }, { id: 120, text: 'latest' },
  ]).map((item) => item.id), [20, 40, 80, 120])
})

test('native chats get their own read-only route and an exact RMA link gets no second row', () => {
  const id = '11111111111111111111111111111111'
  const tied = '22222222222222222222222222222222'
  const archived = '33333333333333333333333333333333'
  const rows = [
    { id, app: 'claude', cwd: 'C:/Atlas', title: 'Fix export', created_at: 11, updated_at: 25 },
    { id: tied, app: 'codex', rma_session_id: 'rma-id', title: 'Existing RMA chat' },
    { id: archived, app: 'codex', archived: true, title: 'Old chat' },
  ]
  const index = nativeChatIndex(rows, [{ id: 'rma-id' }])
  assert.deepEqual(index.sessions.map((row) => row.id), ['native-' + id, 'native-' + archived])
  assert.equal(index.sessions[0].created_at, 11, 'a past chat keeps its place in Newest first')
  assert.equal(index.links.get('rma-id'), 'native-' + tied)
  assert.equal(index.byId.get('native-' + tied).title, 'Existing RMA chat')
  assert.ok(isNativeChatId('native-' + id))
  assert.ok(!isNativeChatId('rma-id'))
  assert.ok(index.sessions.every((row) => row.status === 'idle' && !row.executor))
  assert.equal(nativeChatIndex(rows, []).sessions.length, 3)
})
test('a chat RMA runs is never listed again from its App\'s own history', () => {
  const rows = ['a', 'b', 'c'].map((letter) => ({ id: letter.repeat(32), app: 'claude', cwd: 'C:/Atlas', title: letter }))
  rows[0].managed = true
  Object.assign(rows[1], { managed: true, rma_session_id: 'rma-id' })
  const index = nativeChatIndex(rows, [{ id: 'rma-id' }])
  assert.deepEqual(index.sessions.map((row) => row.title), ['c'])
  assert.equal(index.links.get('rma-id'), 'native-' + rows[1].id)
  assert.ok(index.byId.has('native-' + rows[0].id), 'a link to it still opens')
})
test('follow live only when already at the end', () => {
  assert.equal(shouldFollowLive({ scrollHeight: 1240, scrollTop: 800, clientHeight: 420 }), true)
  assert.equal(shouldFollowLive({ scrollHeight: 1240, scrollTop: 600, clientHeight: 420 }), false)
})

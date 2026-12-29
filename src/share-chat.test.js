import assert from 'node:assert/strict'
import test from 'node:test'
import { handChoices, handWords, mayShare, onSharedChatsChanged, readShare, shareChat, shareProblem, sharingTeams, startingTeam, stopSharing } from './share-chat.js'
import { sawChats, teamsWithNews } from './team-news.js'

const teams = [{ id: 'a', role: 'owner' }, { id: 'b', role: 'member' }, { id: 'c', role: 'viewer' }]

test('sharing and stopping tell every list that shows shared chats', async () => {
  const calls = []
  let told = 0
  const leave = onSharedChatsChanged(() => { told += 1 })
  const api = { call: async (method, path, body) => {
    calls.push([method, path, body])
    return method === 'DELETE' ? null : { share: { id: 's', team_id: 'a' } }
  } }
  assert.equal((await shareChat(api, 'chat 1', 'a')).id, 's')
  await stopSharing(api, 'chat 1')
  leave()
  assert.equal((await readShare(api, 'chat 1')).team_id, 'a')
  assert.deepEqual(calls.map(([method, path]) => `${method} ${path}`), ['POST /sessions/chat%201/share', 'DELETE /sessions/chat%201/share', 'GET /sessions/chat%201/share'])
  assert.deepEqual(calls[0][2], { team_id: 'a' })
  assert.equal(told, 2)
})

test('the question starts with the team asked for, then the one it is shared with, then the last one', () => {
  const mine = sharingTeams(teams)
  assert.deepEqual(sharingTeams([{ id: 'l', name: 'L', role: 'owner', locked: true }]), [])
  assert.deepEqual(mine.map(({ id }) => id), ['a', 'b'])
  assert.equal(startingTeam(mine, { asked: 'b', last: 'a' }).id, 'b')
  assert.equal(startingTeam(mine, { shared: 'b', last: 'a' }).id, 'b')
  assert.equal(startingTeam(mine, { last: 'b' }).id, 'b')
  // A team that was left, or that only lets this person read, is not offered.
  assert.equal(startingTeam(mine, { last: 'c' }).id, 'a')
  assert.equal(startingTeam([], {}), null)
})

test('a chat is handed to members, never to a viewer or to yourself', async () => {
  const row = (id, role = 'member') => ({ account_id: id, email: `${id}@x.dev`, role })
  const people = handChoices([row('me', 'owner'), row('sam'), row('vi', 'viewer'), row('lee', 'admin')], 'me', ['sam'])
  assert.deepEqual(people.map((one) => one.account_id), ['sam', 'lee'])
  assert.equal(handWords(people), 'sam@x.dev and lee@x.dev')
  assert.equal(handWords([...people, row('ana')]), '3 people')
  const sent = []
  const api = { call: async (_method, _path, body) => { sent.push(body); return { share: {} } } }
  await shareChat(api, 'c', 'a', ['sam'])
  await shareChat(api, 'c', 'a', [])
  assert.deepEqual(sent, [{ team_id: 'a', hands: ['sam'] }, { team_id: 'a', hands: [] }])
})

test('only a chat of your own on a computer that answers can be shared', () => {
  assert.equal(mayShare({ teams, access: 'here', own: true }), true)
  assert.equal(mayShare({ teams, access: 'remote', own: true }), true)
  assert.equal(mayShare({ teams, access: 'offline', own: true }), false)
  assert.equal(mayShare({ teams, access: 'here', own: false }), false)
  assert.equal(mayShare({ teams: null, access: 'here', own: true }), false)
})

test('a computer with an older RMA is named', () => {
  assert.equal(shareProblem(Object.assign(new Error('Not found'), { status: 404 }), 'Studio PC'), 'Update RMA on Studio PC to share its chats.')
  assert.equal(shareProblem(Object.assign(new Error('Too many shared chats.'), { status: 409, code: 'too_many_shares' }), 'x'), 'Too many shared chats.')
})

test('a team has news until its chats have been on screen', () => {
  const rows = [{ id: 'a', shared_at: 5 }, { id: 'b', shared_at: null }, { id: 'c' }]
  assert.deepEqual(teamsWithNews(rows, {}), ['a'])
  const seen = sawChats('me', rows[0], {})
  assert.deepEqual(seen, { a: 5 })
  assert.deepEqual(teamsWithNews(rows, seen), [])
  assert.equal(sawChats('me', rows[0], seen), null)
  assert.deepEqual(teamsWithNews([{ id: 'a', shared_at: 6 }], seen), ['a'])
})

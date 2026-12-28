import assert from 'node:assert/strict'
import test from 'node:test'
import {
  followShared, newestThatFit, readAgainIn, readProblem, saidInShared, sharedApi, sharedChat, sharedPicture, shareState, sharesAnswer, wholeShared,
} from './shared-chat.js'

const refusal = (status, code) => Object.assign(new Error('x'), { status, code })
const said = (seq, text, role = 'user') => ({ type: 'message.added', seq, at: seq, message: { id: 'm' + seq, role, turn: 0, text } })

test('the list puts working chats first, then the latest to have moved', () => {
  const row = (id, extra) => ({ id, key: 'k', online: true, working: false, active_at: 1, ...extra })
  const rows = sharesAnswer({ shares: [row('old'), row('new', { active_at: 9 }), row('busy', { working: true }), row('off', { working: true, online: false }), { id: 'no-key' }] })
  assert.deepEqual(rows.map(({ id }) => id), ['busy', 'new', 'off', 'old'])
  assert.throws(() => sharesAnswer({}), /incomplete/)
})

test('a chat whose computer is off says so before anything else', () => {
  assert.equal(shareState({ online: false, working: true }), 'Computer offline')
  assert.equal(shareState({ online: true, working: true }), 'Working')
  assert.match(shareState({ online: true, active_at: 1000 }, 1000_000 + 5 * 60_000), /^Active .*5/)
  assert.equal(shareState({ online: true, active_at: 0 }), '')
})

test('reading ends when the share does, and waits when only the computer is away', () => {
  assert.equal(readProblem(refusal(404, 'share_not_found'), 'a@x.dev').over, true)
  assert.equal(readProblem(refusal(403, 'forbidden'), 'a@x.dev').over, true)
  const away = readProblem(refusal(503, 'share_offline'), 'a@x.dev')
  assert.deepEqual([away.over, away.offline], [false, true])
  assert.match(away.words, /^a@x\.dev’s computer is offline/)
  assert.match(readProblem(refusal(503, 'share_offline'), 'You').words, /^Your computer/)
  assert.equal(readProblem(refusal(0, 'network'), 'You').over, false)
  assert.deepEqual([0, 1, 9].map(readAgainIn), [1000, 2000, 15_000])
})

test('following reads the newest part once, then waits for what comes after it, and carries on after a failure', async () => {
  const stop = new AbortController()
  const asked = []
  const pages = []
  const problems = []
  const answers = [{ events: [said(5, 'a')], next: 6, working: true }, refusal(503, 'share_offline'), { events: [said(6, 'b')], next: 7, working: false }, refusal(404, 'share_not_found')]
  await followShared(async (question) => {
    asked.push(question)
    const answer = answers.shift()
    if (answer instanceof Error) throw answer
    return answer
  }, { who: 'a@x.dev', signal: stop.signal, onPage: (page, first) => pages.push([page.next, first]), onProblem: ({ over }) => problems.push(over), rest: async () => {} })
  assert.deepEqual(asked, [
    { q: 'read' }, { q: 'read', from: 6, wait: true, working: true },
    { q: 'read', from: 6, wait: true, working: true }, { q: 'read', from: 7, wait: true, working: false },
  ])
  assert.deepEqual(pages, [[6, true], [7, false]])
  assert.deepEqual(problems, [false, true])
})

test('closing the chat stops the reading without a word', async () => {
  const stop = new AbortController()
  await followShared(async () => {
    stop.abort()
    throw new Error('aborted')
  }, { who: 'You', signal: stop.signal, onPage: () => assert.fail('no page'), onProblem: () => assert.fail('no problem') })
})

test('continuing reads every older part, and an answer that is no older ends it', async () => {
  const older = { 5: { events: [said(3, 'c'), said(4, 'd')], before: 3 }, 3: { events: [said(1, 'a'), said(2, 'b')], before: 3 } }
  const all = await wholeShared(async ({ before }) => older[before], { events: [said(5, 'e')], before: 5 })
  assert.deepEqual(all.map(({ seq }) => seq), [1, 2, 3, 4, 5])
})

test('what is carried over is what was said, the newest of it when it is too much', () => {
  const events = [said(1, 'ask'), { type: 'tool.started', seq: 2, name: 'Read', call_id: 's2' }, said(3, '  '), said(4, 'answer', 'assistant')]
  const messages = saidInShared(events)
  assert.deepEqual(messages, [{ role: 'user', text: 'ask' }, { role: 'assistant', text: 'answer' }])
  assert.deepEqual(newestThatFit(messages), messages)
  assert.deepEqual(newestThatFit(messages, 70), [messages[1]])
})

test('a shared chat is drawn like any chat, and leaves out a step whose start is on an older page', () => {
  const row = { id: 'one', app: 'claude', title: 'Listed', active_at: 1 }
  const chat = sharedChat(row, { title: 'Now', working: true, events: [
    { type: 'tool.result', seq: 1, turn: 0, call_id: 's0', name: 'Read', is_error: false, output: '' }, said(2, 'hello'),
  ] })
  assert.deepEqual([chat.id, chat.title, chat.status, chat.shared], ['shared-one', 'Now', 'running', true])
  assert.equal(chat.timeline.length, 1)
  assert.equal(sharedChat(row, null).title, 'Listed')
})

test('a picture is put together from its parts', async () => {
  const parts = ['ab', 'cd', 'e']
  const asked = []
  const blob = await sharedPicture(async ({ offset }) => {
    asked.push(offset)
    return { mime: 'image/png', size: 5, data: btoa(parts.shift()) }
  }, 'b1')
  assert.deepEqual(asked, [0, 2, 4])
  assert.equal(blob.type, 'image/png')
  assert.equal(await blob.text(), 'abcde')
})

test('nothing about a shared chat is asked of the reader’s own computer', async () => {
  const calls = []
  const api = sharedApi({ call: async (method, path) => { calls.push(path) } }, 'shared-one', async () => 'picture')
  await assert.rejects(api.call('GET', '/sessions/shared-one/context'), (error) => error.status === 404)
  await api.call('GET', '/capabilities')
  assert.deepEqual(calls, ['/capabilities'])
  assert.equal(await api.blob('b1'), 'picture')
})

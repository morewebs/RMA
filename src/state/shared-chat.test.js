import assert from 'node:assert/strict'
import test from 'node:test'
import {
  actOnShared, followShared, handedCalls, newestThatFit, olderPage, readAgainIn, readProblem, saidInShared, sharedApi, sharedChat, sharedPage, sharedPicture, shareState,
  sharesAnswer, wholeShared, withinWindow, withOlder, withPage,
} from './shared-chat.js'

const refusal = (status, code) => Object.assign(new Error('x'), { status, code })
const page = (extra) => ({ part: 'p', next: 9, working: false, events: [], before: null, ...extra })
const said = (seq, text, role = 'user') => ({ type: 'message.added', seq, at: seq, message: { id: 'm' + seq, role, turn: 0, text } })

test('the list puts working chats first, then the latest to have moved', () => {
  const row = (id, extra) => ({ id, key: 'k', online: true, working: false, active_at: 1, ...extra })
  const rows = sharesAnswer({ shares: [row('old'), row('new', { active_at: 9 }), row('busy', { working: true }), row('off', { working: true, online: false }), { id: 'no-key' }] })
  assert.deepEqual(rows.map(({ id }) => id), ['busy', 'new', 'off', 'old'])
  assert.throws(() => sharesAnswer({}), /incomplete/)
  assert.deepEqual(sharesAnswer({ shares: [{ id: 'a', key: 'k', title: {}, app: 7 }] })[0], { id: 'a', key: 'k', title: 'New chat', app: '', email: 'A teammate' })
})

test('a chat whose computer is off says so before anything else', () => {
  assert.equal(shareState({ online: false, working: true }), 'Computer offline')
  assert.equal(shareState({ online: true, working: true }), 'Working')
  assert.match(shareState({ online: true, active_at: 1000 }, 1000_000 + 5 * 60_000), /^Active .*5/)
  assert.equal(shareState({ online: true, active_at: 0 }), '')
})

test('a chat handed to you comes first, and says when its App waits', () => {
  const row = (id, extra) => ({ id, key: 'k', online: true, active_at: 1, ...extra })
  const rows = sharesAnswer({ shares: [row('busy', { working: true }), row('yours', { can_reply: true }), row('asks', { can_reply: true, waiting: true, working: true })] })
  assert.deepEqual(rows.map(({ id }) => id), ['asks', 'yours', 'busy'])
  assert.equal(shareState(rows[0]), 'Needs an answer')
  assert.equal(shareState(rows[1]), 'You can reply')
  // Somebody else's to answer.
  assert.equal(shareState(row('x', { waiting: true, working: true })), 'Working')
})

const handed = (extra) => page({ token: 'w1', chat: { status: 'waiting', queue: [{ id: 'q', text: 'next', at: 1, by: 'a@x.dev' }, 7], queue_paused: false }, ...extra })
const asks = { type: 'decision.requested', seq: 2, decision: { id: 'd', turn: 0, kind: 'permission', state: 'pending', harness_request: { tool_name: 'Bash', input: { command: 'ls' } }, options: [{ id: 'allow', label: 'Allow' }, null] } }

test('who a chat is handed to gets its steps, its requests and how it stands', () => {
  const read = sharedPage(handed({ working: true, events: [
    { ...said(1, 'hi'), message: { ...said(1, 'hi').message, by: 'a@x.dev' } }, asks,
    { type: 'tool.started', seq: 3, turn: 0, name: 'Bash', call_id: 'c', input: { command: 'ls' } },
    { type: 'tool.result', seq: 4, turn: 0, name: 'Bash', call_id: 'c', output: 'a.txt' }, { type: 'queue.moved', seq: 5 },
  ] }))
  assert.equal(read.handed.token, 'w1')
  const chat = sharedChat({ id: 's', title: 't', app: 'claude' }, withPage(null, read, true))
  assert.deepEqual([chat.status, chat.running, chat.handed, chat.resumable, chat.pendingDecisionId], ['waiting', true, true, true, 'd'])
  assert.deepEqual(chat.queue.map(({ id, by }) => [id, by]), [['q', 'a@x.dev']])
  assert.equal(chat.timeline[0].by, 'a@x.dev')
  assert.equal(chat.timeline.find(({ kind }) => kind === 'decision').options.length, 1)
  assert.equal(chat.timeline.find(({ kind }) => kind === 'tool').result, 'a.txt')
  // The same answer without the word is the team's: nothing in it asks.
  assert.deepEqual(sharedPage(page({ events: [asks] })).events, [])
  assert.equal(sharedChat({ id: 's' }, withPage(null, sharedPage(page()), true)).handed, undefined)
})

test('an act is done once: a new word is read, and the same id goes out again', async () => {
  const sent = []
  const answers = [{ ok: false, code: 'stale' }, { ok: false, code: 'pending' }, { ok: true }]
  const ways = { ask: async () => handed({ token: 'w2' }), act: async (question) => { sent.push(question); return answers.shift() }, word: () => 'w1' }
  const { sendPrompt, answerDecision } = handedCalls((what, requestId) => actOnShared(ways, what, { requestId, rest: async () => {} }), () => 'new')
  await sendPrompt('c', ' hello ', [], [], { requestId: 'r' })
  assert.deepEqual(sent.map(({ token, request_id, do: what, text }) => [token, request_id, what, text]), [['w1', 'r', 'send', 'hello'], ['w2', 'r', 'send', 'hello'], ['w2', 'r', 'send', 'hello']])
  answers.push({ ok: true }, { ok: true })
  await answerDecision('d', 'allow')
  await answerDecision('d', { kind: 'skip' })
  assert.deepEqual(sent.slice(3).map(({ choice, reply }) => choice ?? reply), ['allow', { kind: 'skip' }])
  await assert.rejects(sendPrompt('c', 'x'.repeat(50_000)), /too long/)
})

test('an act that got no answer keeps its id for another try, and a refusal does not', async () => {
  const run = (act, ask = async () => page()) => actOnShared({ ask, act, word: () => 'w1' }, { do: 'interrupt' }, { requestId: 'r', rest: async () => {} })
  await assert.rejects(run(async () => { throw refusal(0, 'network') }), (error) => error.requestId === 'r')
  await assert.rejects(run(async () => { throw refusal(403, 'cannot_reply') }), (error) => error.requestId === undefined)
  await assert.rejects(run(async () => ({ ok: false, code: 'pending' })), (error) => error.code === 'still_working' && error.requestId === 'r')
  await assert.rejects(run(async () => ({ ok: false, code: 'failed', error: 'No.' })), (error) => error.status === 409 && error.message === 'No.' && !error.requestId)
  // Taken back meanwhile: the chat reads as the team's.
  await assert.rejects(run(async () => ({ ok: false, code: 'stale' })), (error) => error.code === 'cannot_reply')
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
  const answers = [page({ events: [said(5, 'a')], next: 6, working: true }), refusal(503, 'share_offline'), page({ events: [said(6, 'b')], next: 7 }), refusal(404, 'share_not_found')]
  await followShared(async (question) => {
    asked.push(question)
    const answer = answers.shift()
    if (answer instanceof Error) throw answer
    return answer
  }, { who: 'a@x.dev', signal: stop.signal, onPage: ({ next }, first) => pages.push([next, first]), onProblem: ({ over }) => problems.push(over), rest: async () => {} })
  assert.deepEqual(asked, [
    { q: 'read' }, { q: 'read', from: 6, part: 'p', wait: true, working: true },
    { q: 'read', from: 6, part: 'p', wait: true, working: true }, { q: 'read', from: 7, part: 'p', wait: true, working: false },
  ])
  assert.deepEqual(pages, [[6, true], [7, false]])
  assert.deepEqual(problems, [false, true])
})

test('a chat that was rewound is shown anew, without what was taken back', async () => {
  let live = null
  const answers = [page({ events: [said(1, 'keep'), said(2, 'taken back')], next: 3 }), page({ part: 'q', events: [said(1, 'keep')], next: 2 }), refusal(404, 'share_not_found')]
  await followShared(async () => {
    const answer = answers.shift()
    if (answer instanceof Error) throw answer
    return answer
  }, { who: 'You', signal: new AbortController().signal, onPage: (one, first) => { live = withPage(live, one, first) }, onProblem: () => {}, rest: async () => {} })
  assert.deepEqual(live.events.map(({ message }) => message.text), ['keep'])
  // An older part of the chat as it was is not put in front of it.
  assert.equal(await olderPage(async () => page({ part: 'r', events: [said(0, 'x')] }), { ...live, before: 1 }), null)
})

test('a computer that answers at once is not asked without a pause', async () => {
  const rests = []
  const stop = new AbortController()
  let asked = 0
  await followShared(async () => {
    asked += 1
    if (asked === 4) stop.abort()
    return page()
  }, { who: 'You', signal: stop.signal, onPage: () => {}, onProblem: () => assert.fail('no problem'), rest: async (ms) => { rests.push(ms) }, now: () => 0 })
  assert.deepEqual(rests, [400, 400, 400])
})

test('an answer is taken apart by name, and what is not part of a shared chat is left out', () => {
  const blob = 'a'.repeat(64)
  const read = sharedPage({ part: 'p', next: 9, title: { a: 1 }, app: 'claude', working: 'yes', before: -1, events: [
    null, 'x', { type: 'message.added', seq: 'one', message: {} }, { type: 'message.added', seq: 1 },
    { type: 'decision.requested', seq: 2, decision: { id: 'd' } }, { type: 'constructor', seq: 3 },
    { type: 'message.added', seq: 4, message: { id: 'theirs', role: 'user', turn: 0, text: { a: 1 }, images: [{ blob, mime: 'image/svg+xml' }, { blob, mime: 'image/png' }, { blob: '../x', mime: 'image/png' }], origin: { chat: 'mine', title: 'a' } } },
    { type: 'message.added', seq: 5, message: { role: 'system', text: 'x' } },
    { type: 'tool.started', seq: 6, turn: 1, name: 'Read', call_id: 's6', input: { command: 'x' }, shown: [1] },
  ] })
  assert.deepEqual([read.title, read.working, read.before], ['New chat', false, null])
  assert.deepEqual(read.events, [
    { type: 'message.added', seq: 4, message: { id: 'm4', turn: 0, role: 'user', text: '', images: [{ blob, mime: 'image/png' }], origin: { kind: 'agent', chat: '', title: 'a', report: false } } },
    { type: 'tool.started', seq: 6, turn: 1, name: 'Read', call_id: 's6', input: {} },
  ])
  for (const wrong of [null, {}, { part: 'p', next: 1, events: {} }, { part: 'p', next: null, events: [] }]) {
    assert.throws(() => sharedPage(wrong), /could not be read/)
  }
})

test('the window holds only so much of a chat, the newest of it', () => {
  const events = [1, 2, 3, 4].map((seq) => said(seq, 'x'))
  assert.deepEqual(withinWindow({ events, before: 1 }), { events, before: 1, full: false })
  const kept = withinWindow({ events, before: null }, { mostEvents: 2 })
  assert.deepEqual([kept.events.map(({ seq }) => seq), kept.before, kept.full], [[3, 4], 3, true])
  const live = { part: 'p', events: [said(5, 'e')], before: 5 }
  assert.deepEqual(withOlder(live, page({ events: [said(4, 'd')], before: 4 })).before, 4)
  // An answer that is no older ends it.
  assert.equal(withOlder(live, page({ before: 5 })).before, null)
})

test('closing the chat stops the reading without a word', async () => {
  const stop = new AbortController()
  await followShared(async () => {
    stop.abort()
    throw new Error('aborted')
  }, { who: 'You', signal: stop.signal, onPage: () => assert.fail('no page'), onProblem: () => assert.fail('no problem') })
})

test('continuing reads every older part, and an answer that is no older ends it', async () => {
  const older = { 5: page({ events: [said(3, 'c'), said(4, 'd')], before: 3 }), 3: page({ events: [said(1, 'a'), said(2, 'b')], before: 3 }) }
  const live = { part: 'p', events: [said(5, 'e')], before: 5 }
  const all = await wholeShared(async ({ before }) => older[before], live)
  assert.deepEqual(all.map(({ seq }) => seq), [1, 2, 3, 4, 5])
  await assert.rejects(wholeShared(async () => page({ part: 'q' }), live), /just changed/)
  await assert.rejects(wholeShared(async () => assert.fail('not asked'), live, AbortSignal.abort()), { name: 'AbortError' })
})

test('continuing stops asking once a new chat could not take more', async () => {
  let asked = 0
  const endless = async ({ before }) => {
    asked += 1
    return page({ events: [said(before - 1, 'x'.repeat(100))], before: before - 1 })
  }
  const live = { part: 'p', events: [said(9000, 'x')], before: 9000 }
  await wholeShared(endless, live, undefined, { most: 1000 })
  assert.ok(asked < 10, `${asked}`)
  asked = 0
  await wholeShared(endless, live, undefined, { pages: 5 })
  assert.equal(asked, 5)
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
  const parts = ['GIF89a', 'cd', 'e']
  const asked = []
  const blob = await sharedPicture(async ({ offset }) => {
    asked.push(offset)
    return { mime: 'text/html', size: 9, data: btoa(parts.shift()) }
  }, 'b1')
  assert.deepEqual(asked, [0, 6, 8])
  // Its own bytes say what it is.
  assert.equal(blob.type, 'image/gif')
  assert.equal(await blob.text(), 'GIF89acde')
  for (const answer of [{ size: 4, data: btoa('<svg') }, { size: 2 ** 40, data: btoa('GIF89a') }, { size: 9, data: '' }, { size: 3, data: btoa('GIF89a') }]) {
    await assert.rejects(sharedPicture(async () => answer, 'b1'), /could not be read/)
  }
})

test('nothing about a shared chat is asked of the reader’s own computer', async () => {
  const calls = []
  const api = sharedApi({ call: async (method, path) => { calls.push(path) } }, 'shared-one', async () => 'picture')
  await assert.rejects(api.call('GET', '/sessions/shared-one/context'), (error) => error.status === 404)
  await api.call('GET', '/capabilities')
  assert.deepEqual(calls, ['/capabilities'])
  assert.equal(await api.blob('b1'), 'picture')
})

test('a chat that is taken back stops where it was', () => {
  const live = { title: 'Now', working: true, handed: { chat: { status: 'running', queue: [{ id: 'q', text: 'Next' }] } }, events: [
    { seq: 1, type: 'turn.started', turn_id: 't' }, { seq: 2, type: 'message.delta', turn_id: 't', text: 'Half' },
  ] }
  const chat = sharedChat({ id: 's' }, live, true)
  assert.equal(chat.over, true)
  assert.equal(chat.handed, undefined)
  assert.equal(chat.status, 'idle')
  assert.ok(!chat.queue?.length)
  assert.ok(!chat.timeline.some(({ kind }) => kind === 'stream'))
})

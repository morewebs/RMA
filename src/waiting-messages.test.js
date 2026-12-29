import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import { RETRY_MS, createWaitingMessages, createWaitingSender, shownIn } from './waiting-messages.js'

const disk = () => {
  const values = new Map()
  return { getItem: (key) => values.get(key) ?? null, setItem: (key, value) => values.set(key, value), removeItem: (key) => values.delete(key) }
}
const store = (storage = disk()) => {
  let next = 1
  return createWaitingMessages({ storage: () => storage, newId: () => `r${next++}`, now: () => 5 })
}
const hold = (waiting, chat, text, account = 'me') => waiting.hold({ chat, account, words: text, text })
const calm = () => new Promise((done) => setImmediate(done))
const unanswered = () => Object.assign(new Error('failed to fetch'), { status: 0, requestId: 'asked' })
const answered = (status, words) => Object.assign(new Error(words), { status })

test('a held message lasts through closing RMA and is the same list until it changes', () => {
  const storage = disk()
  const waiting = store(storage)
  hold(waiting, 'tax', 'Fix the rounding')
  hold(waiting, 'tax', 'Theirs', 'someone-else')
  assert.equal(waiting.of('tax', 'me'), waiting.of('tax', 'me'))
  assert.deepEqual(store(storage).of('tax', 'me').map(({ text }) => text), ['Fix the rounding'])
  assert.deepEqual(waiting.of('hooks', 'me'), [])
  waiting.forget()
  assert.deepEqual(store(storage).all(), [])
})

test('a damaged store holds nothing, and one that cannot be written still works', () => {
  const storage = disk()
  storage.setItem('openremote-waiting-messages', '[{"id":"a"},4]')
  assert.deepEqual(store(storage).all(), [])
  const waiting = createWaitingMessages({ storage: () => { throw new Error('denied') }, newId: () => 'r1' })
  hold(waiting, 'tax', 'Hello')
  assert.equal(waiting.all().length, 1)
})

test('messages go when their machine is back, in order, one of a chat at a time', async () => {
  const waiting = store()
  const sender = createWaitingSender({ waiting })
  hold(waiting, 'tax', 'one')
  hold(waiting, 'tax', 'two')
  hold(waiting, 'rank', 'other')
  const sent = []
  const open = []
  let online = false
  const shell = { reach: ({ chat }) => online && chat === 'tax', deliver: (row) => { sent.push(row.text); return new Promise((done) => open.push(done)) } }
  sender.run(shell)
  assert.deepEqual(sent, [], 'its machine is away')
  online = true
  sender.run(shell)
  sender.run(shell)
  assert.deepEqual(sent, ['one'])
  open.shift()()
  await calm()
  assert.deepEqual(sent, ['one', 'two'])
  open.shift()()
  await calm()
  assert.deepEqual(waiting.all().map(({ text }) => text), ['other'], 'the other machine is still away')
})

test('a machine that leaves again keeps its message waiting, and one that is slow is asked again under the same id', async () => {
  const waiting = store()
  const timers = []
  const sender = createWaitingSender({ waiting, later: (go, ms) => { timers.push({ go, ms }); return timers.length }, stop: () => {} })
  hold(waiting, 'tax', 'one')
  let online = true
  let answer = () => { online = false; throw unanswered() }
  const ids = []
  const shell = { reach: () => online, deliver: async (row) => { ids.push(row.request); return answer() } }
  sender.run(shell)
  await calm()
  assert.equal(waiting.all()[0].why, null, 'not a failure')
  assert.equal(waiting.all()[0].tried, true, 'it may have arrived')
  assert.equal(timers.length, 0, 'nothing to ask while it is away')
  online = true
  answer = () => { throw unanswered() }
  sender.run(shell)
  await calm()
  assert.equal(timers[0].ms, RETRY_MS[0])
  sender.run(shell)
  await calm()
  assert.equal(ids.length, 2, 'not before the pause is over')
  answer = () => null
  timers[0].go()
  await calm()
  assert.deepEqual(ids, ['r1', 'r1', 'r1'])
  assert.deepEqual(waiting.all(), [])
})

test('a refusal is said, and holds back what was written after it', async () => {
  const waiting = store()
  const sender = createWaitingSender({ waiting })
  hold(waiting, 'tax', '/nope')
  hold(waiting, 'tax', 'then this')
  const sent = []
  const told = []
  const shell = {
    reach: () => true,
    deliver: async (row) => { sent.push(row.text); throw new Error('This App has no /nope.') },
    failed: (row, why) => told.push([row.chat, why]),
  }
  sender.run(shell)
  await calm()
  sender.run(shell)
  await calm()
  assert.deepEqual(sent, ['/nope'])
  assert.equal(waiting.all()[0].why, 'This App has no /nope.')
  assert.equal(waiting.all()[0].again, false)
  assert.deepEqual(told, [['tax', 'This App has no /nope.']], 'said once')
  waiting.dropChats(new Set(['tax']))
  assert.deepEqual(waiting.all(), [])
})

test('a message the machine refused goes out under a new id, once for all windows', async () => {
  const waiting = store()
  const sender = createWaitingSender({ waiting, later: () => 1, stop: () => {} })
  hold(waiting, 'tax', 'one')
  const ids = []
  let answer = () => { throw answered(503, 'gpu-box is offline') }
  const shell = { reach: () => true, deliver: async (row) => { ids.push(row.request); return answer() } }
  const again = async () => {
    const next = createWaitingSender({ waiting, later: () => 1, stop: () => {} })
    next.run(shell)
    await calm()
  }
  sender.run(shell)
  await calm()
  assert.equal(waiting.all()[0].tried, false, 'it never left')
  answer = () => { throw unanswered() }
  await again()
  answer = () => { throw answered(503, 'gpu-box is offline') }
  await again()
  assert.equal(waiting.all()[0].tried, true, 'the try before may have arrived')
  answer = () => { throw answered(409, 'The chat is stopping.') }
  await again()
  assert.equal(waiting.all()[0].tried, false)
  answer = () => null
  await again()
  assert.deepEqual(ids, ['r1', 'r1', 'r1', 'r1', 'r2'])

  const row = hold(waiting, 'tax', 'two')
  waiting.refused(row.id, row.request)
  const { request } = waiting.all()[0]
  waiting.refused(row.id, row.request)
  assert.equal(waiting.all()[0].request, request, 'the second window hears the same refusal')
})

test('the chat is made ready first, and a message taken back meanwhile does not go', async () => {
  const waiting = store()
  const sender = createWaitingSender({ waiting })
  const [one] = [hold(waiting, 'tax', 'one'), hold(waiting, 'tax', 'two')]
  const seen = []
  let open
  const shell = {
    reach: () => true,
    ready: ({ text }) => { seen.push(`ready ${text}`); return text === 'one' ? new Promise((done) => { open = done }) : null },
    deliver: async ({ text }) => { seen.push(text) },
  }
  sender.run(shell)
  waiting.drop(one.id)
  open()
  await calm()
  assert.deepEqual(seen, ['ready one', 'ready two', 'two'])
  assert.deepEqual(waiting.all(), [])
})

test('a changed message goes back to its place, or last once the one after it has gone', () => {
  const waiting = store()
  const [one, two] = [hold(waiting, 'tax', 'one'), hold(waiting, 'tax', 'two')]
  hold(waiting, 'rank', 'other')
  const texts = () => waiting.of('tax', 'me').map(({ text }) => text)
  waiting.drop(one.id)
  waiting.hold({ chat: 'tax', account: 'me', words: 'uno', text: 'uno', before: two.id })
  assert.deepEqual(texts(), ['uno', 'two'])
  waiting.hold({ chat: 'tax', account: 'me', words: 'late', text: 'late', before: 'gone' })
  assert.deepEqual(texts(), ['uno', 'two', 'late'])
  assert.deepEqual([...waiting.chats()], ['tax', 'rank'])
  assert.equal(waiting.chats(), waiting.chats(), 'the same set until it changes')
})

test('a message the chat shows already is known by its words, once it went out', () => {
  const said = (text) => ({ kind: 'message', role: 'user', text })
  const row = { text: 'Go on', tried: true }
  assert.equal(shownIn(row, { queue: [{ text: 'Go on ' }] }), true)
  assert.equal(shownIn(row, { timeline: [said('Go on')] }), true)
  assert.equal(shownIn(row, { timeline: [said('Go on'), said('Then this')] }), false, 'an older one is another message')
  assert.equal(shownIn({ ...row, tried: false }, { queue: [{ text: 'Go on' }] }), false)
  assert.equal(shownIn(row), false)
})

test('a page that leaves during a send keeps the message', async () => {
  const waiting = store()
  const sender = createWaitingSender({ waiting })
  hold(waiting, 'tax', 'one')
  sender.run({ reach: () => true, deliver: async () => { throw unanswered() } })
  sender.end()
  await calm()
  assert.equal(waiting.all()[0].why, null)
})

test('both shells send what waits, and the chat shows it with a way to take it back', () => {
  const source = (name) => readFileSync(new URL(name, import.meta.url), 'utf8')
  for (const shell of ['./App.jsx', './web/WebShell.jsx']) assert.match(source(shell), /useWaitingMessages\(\)/, shell)
  const chat = source('./ChatView.jsx')
  assert.match(chat, /waitingMessages\.hold\(\{/)
  assert.match(source('./ComposerNotices.jsx'), /aria-label=\{waits \? 'Do not send this message'/)
})

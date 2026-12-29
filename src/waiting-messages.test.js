import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import { RETRY_MS, createWaitingMessages, createWaitingSender } from './waiting-messages.js'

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
const unanswered = () => Object.assign(new Error('failed to fetch'), { status: 0 })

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
  const shell = { reach: () => online, deliver: async (row) => { ids.push(row.id); return answer() } }
  sender.run(shell)
  await calm()
  assert.equal(waiting.all()[0].why, null, 'not a failure')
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

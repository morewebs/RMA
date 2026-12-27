import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import { DaemonApi } from './api/daemon.js'
import { createBoardDrafts } from './board-draft.js'
import { createDraftStore } from './composer-drafts.js'
import { createDraftChoices } from './draft-choices.js'
import { consoleError } from './error-copy.js'
import { firstMessageDelivery } from './first-message.js'
import { AFTER_FAILED, createOutbox, hasArrived, placeIn } from './outbox.js'

const disk = () => {
  const values = new Map()
  return {
    get length() { return values.size },
    key: (index) => [...values.keys()][index],
    getItem: (key) => values.get(key) ?? null,
    setItem: (key, value) => values.set(key, value),
    removeItem: (key) => values.delete(key),
  }
}
const pictures = () => {
  const by = new Map()
  let next = 1
  const list = (key) => by.get(key) ?? []
  return {
    list,
    add: (item, key) => { by.set(key, [...list(key), { ...item, id: `p${next++}` }]) },
    remove: (key, id) => { by.set(key, list(key).filter((item) => item.id !== id)) },
  }
}
const desk = (storage = disk(), options) => {
  const drafts = createDraftStore(storage, options)
  const box = pictures()
  return { storage, drafts, box, out: createOutbox({ drafts, box }) }
}
const gate = () => {
  let open, fail
  const wait = new Promise((ok, no) => { open = ok; fail = no })
  return { wait, open, fail }
}
const lost = (requestId) => Object.assign(new Error('The daemon did not answer in time'), { status: 0, requestId })
const refused = (message, status = 409) => Object.assign(new Error(message), { status })
const later = () => new Promise((go) => setTimeout(go, 5))

test('sent words leave the box at once, and whatever is written next is another message', async () => {
  // After the old words, before them, in the middle, or the same again: the box
  // was empty, so none of them can meet what was sent.
  for (const next of ['Second words', ' and more', 'words', 'First words', 'First words and']) {
    const { drafts, out } = desk()
    const answer = gate()
    drafts.write('chat', 'First words')
    const { id, text } = out.take('chat')
    assert.equal(text, 'First words')
    assert.equal(drafts.read('chat'), '')
    const sent = out.send(id, () => answer.wait)
    drafts.write('chat', next)
    answer.open()
    assert.equal((await sent).went, true)
    assert.equal(drafts.read('chat'), next)
    assert.deepEqual(out.list('chat'), [])
  }
})

test('a send that fails keeps its words apart from the new ones, and goes again as it was', async () => {
  const { drafts, out } = desk()
  drafts.write('chat', 'First words')
  const { id } = out.take('chat')
  const asked = []
  const work = (fail) => async (message) => {
    asked.push([message.text, out.asking(id, asked.length ? 'queue' : 'prompt')])
    await later()
    if (fail) throw fail
  }
  const sent = out.send(id, work(lost('one')))
  drafts.write('chat', 'Second words')
  await sent
  const [failed] = out.list('chat')
  assert.deepEqual([failed.state, failed.text, failed.again], ['failed', 'First words', true])
  assert.match(failed.why, /may not have been sent/)
  assert.equal(drafts.read('chat'), 'Second words')
  assert.equal(out.edit('chat', id), false, 'never put into a box with words in it')
  // It may have arrived: the same id and the same way, though the chat works now.
  await out.retry('chat', id, work(null))
  assert.equal(asked[1][1].requestId, 'one')
  assert.equal(asked[1][1].way, 'prompt')
  assert.deepEqual(out.list('chat'), [])
  assert.equal(drafts.read('chat'), 'Second words')
})

test('a refusal is a new request next time, and so is a chat with another setup', async () => {
  const { drafts, out } = desk()
  drafts.write('new', 'Hello')
  const { id } = out.take('new')
  const ids = []
  const work = (what, fail) => async () => {
    const { requestId } = out.asking(id, 'create', what)
    ids.push(requestId)
    if (fail) throw fail(requestId)
  }
  await out.send(id, work(['claude'], () => refused('Busy')))
  await out.retry('new', id, work(['claude'], lost))
  await out.retry('new', id, work(['claude'], lost))
  await out.retry('new', id, work(['codex']))
  assert.notEqual(ids[0], ids[1])
  assert.equal(ids[1], ids[2])
  assert.notEqual(ids[2], ids[3])
})

test('a message RMA itself refuses is back in its box before another key can land', async () => {
  const { drafts, box, out } = desk()
  drafts.write('chat', '/effort huge')
  box.add({ kind: 'image', name: 'a.png' }, 'chat')
  const { id } = out.take('chat')
  const { why } = await out.send(id, async () => { throw consoleError('There is no effort called huge.') })
  assert.equal(why, 'There is no effort called huge.')
  assert.equal(drafts.read('chat'), '/effort huge')
  assert.equal(box.list('chat')[0].name, 'a.png')
  assert.deepEqual(out.list('chat'), [])
  // Later, the box may be in use: the words stay apart, with no useless retry.
  const slow = out.take('chat')
  await out.send(slow.id, async () => { await later(); throw consoleError('No.') })
  assert.equal(drafts.read('chat'), '')
  assert.equal(out.list('chat')[0].again, false)
})

test('pictures go with their message, and ones added meanwhile stay', async () => {
  const { drafts, box, out } = desk()
  drafts.write('chat', 'Look')
  box.add({ kind: 'image', name: 'first.png' }, 'chat')
  const { id, items } = out.take('chat')
  assert.deepEqual([items.map(({ name }) => name), box.list('chat')], [['first.png'], []])
  const sent = out.send(id, async () => { await later(); throw lost('one') })
  box.add({ kind: 'image', name: 'second.png' }, 'chat')
  await sent
  assert.deepEqual(box.list('chat').map(({ name }) => name), ['second.png'])
  assert.equal(out.list('chat')[0].items[0].name, 'first.png')
  assert.equal(out.edit('chat', id), false, 'two sets of pictures are not mixed either')
  box.remove('chat', box.list('chat')[0].id)
  assert.equal(out.edit('chat', id), true)
  assert.equal(box.list('chat')[0].name, 'first.png')
})

test('quick sends go one at a time, in order, and one after a failure waits for the person', async () => {
  const { drafts, out } = desk()
  const log = []
  const put = (text) => { drafts.write('chat', text); return out.take('chat').id }
  const first = gate()
  const one = out.send(put('one'), async () => { log.push('one'); await first.wait; return 'c1' })
  const two = out.send(put('two'), async (_message, { behind, after }) => { log.push(['two', behind, after]) })
  await later()
  assert.deepEqual(log, ['one'])
  assert.deepEqual(out.list('chat').map(({ text }) => text), ['one', 'two'])
  first.open()
  await Promise.all([one, two])
  assert.deepEqual(log, ['one', ['two', true, 'c1']])

  const bad = out.send(put('three'), async () => { await later(); throw refused('Busy') })
  const next = out.send(put('four'), async () => { log.push('four') })
  await Promise.all([bad, next])
  assert.ok(!log.includes('four'), 'not sent ahead of the one before it')
  assert.deepEqual(out.list('chat').map(({ text, why }) => [text, why]), [['three', 'Not sent. Busy.'], ['four', AFTER_FAILED]])
})

test('a message that is making its chat takes the ones behind it along, and settles there', async () => {
  const { drafts, out } = desk()
  drafts.write('new', 'Plan it')
  const made = gate()
  const delivered = gate()
  const first = out.take('new')
  const one = out.send(first.id, async () => {
    await made.wait
    drafts.move('new', 'c1')
    out.move('new', 'c1', { place: { after: null } })
    await delivered.wait
    return 'c1'
  })
  drafts.write('new', 'And book it')
  const two = out.send(out.take('new').id, async (_message, { after }) => { assert.equal(after, 'c1') })
  drafts.write('new', 'half a thought')
  made.open()
  await later()
  assert.deepEqual([out.list('new').length, out.list('c1').length], [0, 2])
  assert.deepEqual([drafts.read('new'), drafts.read('c1')], ['', 'half a thought'])
  // Sent from the chat itself: still behind the two that came along.
  let third = false
  drafts.write('c1', 'third')
  const three = out.send(out.take('c1').id, async () => { third = true })
  await later()
  assert.equal(third, false)
  delivered.fail(lost('p'))
  await Promise.all([one, two, three])
  assert.deepEqual(out.list('c1').map(({ text, state }) => [text, state]), [['Plan it', 'failed'], ['And book it', 'failed'], ['third', 'failed']])
})

test('another box, a split pane of the same chat among them, is never touched', async () => {
  const { drafts, out } = desk()
  drafts.write('chat', 'left')
  drafts.write('chat::two', 'right')
  const { id } = out.take('chat::two')
  await out.send(id, async () => { throw refused('Busy') })
  assert.equal(drafts.read('chat'), 'left')
  assert.deepEqual([out.list('chat').length, out.list('chat::two').length], [0, 1])
})

test('a reload while sending keeps the words, and says what is not known', async () => {
  const before = desk()
  before.drafts.write('chat', 'First words')
  const { id } = before.out.take('chat')
  void before.out.send(id, () => {
    before.out.asking(id, 'prompt')
    return new Promise(() => {})
  })
  before.drafts.write('chat', 'Second words')
  before.drafts.write('other', 'Look at this')
  before.box.add({ kind: 'image' }, 'other')
  void before.out.send(before.out.take('other').id, () => new Promise(() => {}))

  const after = desk(before.storage)
  assert.equal(after.drafts.read('chat'), 'Second words')
  const [cut] = after.out.list('chat')
  assert.deepEqual([cut.text, cut.state, cut.again, cut.unsure], ['First words', 'failed', true, true])
  const [{ asked: first }] = JSON.parse(before.storage.getItem('openremote-draft:chat#held'))
  let asked = null
  await after.out.retry('chat', id, async () => { asked = after.out.asking(id, 'queue') })
  assert.deepEqual([asked.requestId, asked.way], [first.requestId, 'prompt'])
  assert.deepEqual(after.out.list('chat'), [])
  const [bare] = after.out.list('other')
  assert.equal(bare.again, false, 'a message is not sent without the pictures it had')
  assert.match(bare.why, /attachments were not kept/)
  assert.equal(after.out.edit('other', bare.id), true)
  assert.equal(after.drafts.read('other'), 'Look at this')
})

test('an iPhone sign-out takes held messages with it, and a late answer touches nothing', async () => {
  const { storage, drafts, out } = desk(disk(), { accountScoped: true })
  drafts.setAccount('a')
  drafts.write('chat', 'private')
  const { id } = out.take('chat')
  const answer = gate()
  const sent = out.send(id, () => answer.wait)
  drafts.setAccount('b')
  drafts.write('chat', 'mine')
  answer.fail(lost('one'))
  await sent
  assert.deepEqual(out.list('chat'), [])
  assert.equal(drafts.read('chat'), 'mine')
  assert.ok(![...Array(storage.length).keys()].some((i) => storage.getItem(storage.key(i)).includes('private')))
})

test('a message with no answer that shows up in the chat is known to have arrived', () => {
  const user = (id, text) => ({ kind: 'message', role: 'user', id, text })
  const chat = { timeline: [user('m1', 'ok')], queue: [{ id: 'q1', text: 'ok' }] }
  const message = { said: 'ok', place: placeIn(chat) }
  assert.equal(hasArrived(message, chat), false, 'the same words from before are not it')
  assert.equal(hasArrived(message, { ...chat, timeline: [user('m0', 'ok'), ...chat.timeline] }), false, 'nor are older pages')
  assert.equal(hasArrived(message, { ...chat, timeline: [...chat.timeline, user('m2', 'ok')] }), true)
  assert.equal(hasArrived(message, { ...chat, queue: [...chat.queue, { id: 'q2', text: 'ok' }] }), true)
  assert.equal(hasArrived({ said: 'ok', place: null }, chat), false)
  assert.equal(hasArrived({ said: 'ok', place: { after: null } }, chat), true, 'a new chat had nothing before it')
})

test('a sent message stands in for the one its chat has yet to show, and for nothing else', async () => {
  const { storage, drafts, box, out } = desk()
  drafts.write('chat', 'Hello')
  const { id } = out.take('chat')
  await out.send(id, async () => { out.note(id, { said: 'Hello', going: 'prompt', place: { after: null } }) })
  assert.deepEqual(out.list('chat').map(({ state }) => state), ['sent'])
  assert.deepEqual(createOutbox({ drafts: createDraftStore(storage), box }).list('chat'), [], 'not after a reload')
  out.drop('chat', id)
  drafts.write('chat', '1')
  const answer = out.take('chat')
  await out.send(answer.id, async () => { out.note(answer.id, { said: '1', going: 'answer', place: { after: null } }) })
  assert.deepEqual(out.list('chat'), [])
})

test('a board card stays with its message while the chat is being made', async () => {
  const storage = disk()
  const { drafts, out } = desk(storage)
  const links = []
  const board = createBoardDrafts({ drafts, storage, link: (...args) => links.push(args) })
  board.start('new', 't1', 'Fix the date parser')
  const { id } = out.take('new')
  const sent = out.send(id, async () => {
    await later()
    drafts.move('new', 'c1')
    out.move('new', 'c1')
    board.opened('new', 'c1')
  })
  drafts.write('new', 'What is the weather like?')
  await sent
  assert.deepEqual(links, [['t1', 'c1']])
})

test('New chat keeps its choices while its message is on its way', () => {
  const { drafts, out } = desk()
  const choices = createDraftChoices(drafts)
  drafts.write('new', 'Go')
  choices.write('new', { harness: 'codex' })
  out.take('new')
  assert.equal(choices.read('new').harness, 'codex')
  const view = readFileSync(new URL('./NewChat.jsx', import.meta.url), 'utf8')
  assert.match(view, /text === '' && !attached\.length && !held\.length \? null/)
})

test('Enter pressed while something is still loading is a send that waits, not a key that did nothing', () => {
  const fresh = readFileSync(new URL('./NewChat.jsx', import.meta.url), 'utf8')
  assert.match(fresh, /const settling = canPlace && !accountLost\s*&& \(unresolvedProject \|\| waitingForAccount \|\|/)
  assert.match(fresh, /if \(!order\.after\) await settled\(\)\s*return dispatch\.current\(message, order\)/)
  const chat = readFileSync(new URL('./ChatView.jsx', import.meta.url), 'utf8')
  assert.match(chat, /useSettled\(\{ settling: working \|\| savingPermission \}\)/)
  assert.match(chat, /await settled\(\)\s*return dispatch\.current\(message, order\)/)
})

test('no message box clears its own text after a send: the outbox took it', () => {
  for (const file of ['ChatView.jsx', 'NewChat.jsx', 'BotStart.jsx']) {
    const view = readFileSync(new URL(`./${file}`, import.meta.url), 'utf8')
    assert.match(view, /outbox\.take\(composerKey/, file)
    assert.match(view, /<HeldMessages messages=\{held\}/, file)
    assert.doesNotMatch(view, /acknowledge|clearSent/, file)
  }
  assert.match(readFileSync(new URL('./OutsideChat.jsx', import.meta.url), 'utf8'), /moveComposer\([\s\S]{0,160}\{ all: true \}\)/)
})

test('every way to send a message keeps its id when nobody answers', async () => {
  const bodies = []
  const api = new DaemonApi('http://daemon', 'token', '', async (_url, init) => {
    if (init.method === 'GET') return Response.json({ status: 'unknown' }, { status: 404 })
    bodies.push(JSON.parse(init.body))
    throw new TypeError('Failed to fetch')
  })
  api.sleep = async () => {}
  const ways = {
    prompt: (options) => api.prompt('s', 'hi', [], [], options),
    queue: (options) => api.queue('s', 'hi', [], [], options),
    steer: (options) => api.steer('s', 'hi', [], [], options),
  }
  for (const [name, send] of Object.entries(ways)) {
    bodies.length = 0
    const error = await send({}).then(() => null, (err) => err)
    assert.equal(error?.requestId, bodies[0].request_id, name)
    await assert.rejects(send({ requestId: error.requestId }))
    assert.equal(bodies[1].request_id, bodies[0].request_id, name)
  }
  let failure = null
  await assert.rejects(firstMessageDelivery(api, 's', 'hi', [], [], (err) => { failure = err }, 'first-1'))
  assert.equal(failure.requestId, 'first-1')
  assert.equal(bodies.at(-1).request_id, 'first-1')
})

test('a reload during a first message keeps its id, so trying again cannot make a second one', async () => {
  const { storage, drafts, out } = desk()
  drafts.write('new', 'Buy milk')
  const { id } = out.take('new')
  const making = out.asking(id, 'create', ['setup'])
  assert.ok(making.first && making.first !== making.requestId)
  // Before the chat is there, the same press asks for the same two things.
  const early = desk(storage).out
  void early.retry('new', id, () => new Promise(() => {}))
  await later()
  assert.deepEqual(early.asking(id, 'create', ['setup']), making)
  // Once it is, only the message is left to bring, under the id it had.
  out.move('new', 'chat', { place: { after: null } })
  assert.deepEqual(out.asking(id, 'prompt'), { way: 'prompt', what: null, requestId: making.first })
  const after = desk(storage).out
  assert.equal(after.list('chat')[0].state, 'failed')
  void after.retry('chat', id, () => new Promise(() => {}))
  await later()
  const again = after.asking(id, 'queue')
  assert.equal(again.requestId, making.first)
  assert.equal(again.way, 'prompt', 'the daemon answers an id only for the kind of request it knows it from')
})

test('both consoles send the first message under the id its chat was asked for with', () => {
  for (const file of ['./state/console.jsx', './web/console.jsx']) {
    assert.match(readFileSync(new URL(file, import.meta.url), 'utf8'), /firstMessageDelivery\([\s\S]{0,900}?\}, firstRequestId\)/, file)
  }
  for (const file of ['./NewChat.jsx', './BotStart.jsx']) {
    assert.match(readFileSync(new URL(file, import.meta.url), 'utf8'), /firstRequestId: first/, file)
  }
})

test('a chat that holds a message that was not sent is known, also after a reload', async () => {
  const { storage, drafts, out } = desk()
  assert.equal(out.chatsUnsent().size, 0)
  drafts.write('chat::left', 'Hello')
  const { id } = out.take('chat::left')
  const answer = gate()
  const sent = out.send(id, () => answer.wait)
  assert.equal(out.chatsUnsent().size, 0, 'not while it is on its way')
  await later()
  answer.fail(lost('r1'))
  await sent
  assert.equal(out.where(id), 'chat::left')
  const marked = out.chatsUnsent()
  assert.deepEqual([...marked], ['chat'])
  drafts.write('other', 'typing')
  assert.equal(out.chatsUnsent(), marked, 'typing elsewhere draws no list again')
  assert.deepEqual([...desk(storage).out.chatsUnsent()], ['chat'])
  out.drop('chat::left', id)
  assert.equal(out.chatsUnsent().size, 0)
})

test('a New chat page takes over what a closed one could not send, with its ids', async () => {
  const { drafts, out } = desk()
  drafts.write('new::left', 'Hello')
  const { id } = out.take('new::left')
  const asked = out.asking(id, 'create', ['setup'])
  await out.send(id, async () => { await later(); throw lost(asked.requestId) })
  out.move('new::left', 'new', { all: true, same: true })
  void out.retry('new', id, () => new Promise(() => {}))
  await later()
  assert.equal(out.asking(id, 'create', ['setup']).requestId, asked.requestId)
})

test('a message that failed after New chat was left is said, with the way back', () => {
  const page = readFileSync(new URL('./NewChat.jsx', import.meta.url), 'utf8')
  assert.match(page, /if \(key && !isHosted\([^\n]+\)\) showUnsent\(key, id\)/)
  assert.match(page, /if \(asked && focused\) takeUnsent\(composerKey\)/)
  const notice = readFileSync(new URL('./unsent-notice.js', import.meta.url), 'utf8')
  assert.match(notice, /sticky: true, title: 'Message not sent'/)
})

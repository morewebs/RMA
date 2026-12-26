import test from 'node:test'
import assert from 'node:assert/strict'
import { createDraftStore } from './composer-drafts.js'

const storage = () => {
  const values = new Map()
  return {
    get length() { return values.size },
    key: index => [...values.keys()][index],
    getItem: key => values.get(key) ?? null,
    setItem: (key, value) => values.set(key, value),
    removeItem: key => values.delete(key),
  }
}

test('iPhone drafts survive a cold start, but not sign-out or an account switch', () => {
  const disk = storage()
  disk.setItem('unrelated', 'keep')
  const open = () => createDraftStore(disk, { accountScoped: true })
  const first = open()
  first.setAccount('a')
  first.write('new', 'first task')
  first.write('chat', 'unfinished')
  const restarted = open()
  assert.equal(restarted.read('chat'), '')
  restarted.setAccount('a')
  assert.equal(restarted.read('chat'), 'unfinished')
  assert.equal(restarted.read('new'), 'first task')
  restarted.write('new', 'same')
  const sent = restarted.snapshot('new')
  restarted.setAccount('a:b')
  assert.equal(restarted.read('new'), '')
  assert.equal(restarted.read('chat'), '')
  restarted.write('new', 'same')
  restarted.acknowledge('new', sent)
  assert.equal(restarted.read('new'), 'same')
  restarted.setAccount(null)
  assert.equal(restarted.read('new'), '')
  assert.equal(disk.length, 1)
  assert.equal(disk.getItem('unrelated'), 'keep')
})

test('drafts survive store recreation and stay isolated per chat and pane', () => {
  const disk = storage()
  const drafts = createDraftStore(disk)
  drafts.write('new', 'unfinished task')
  drafts.write('chat', 'follow-up')
  drafts.write('chat::split', 'independent follow-up')
  const reloaded = createDraftStore(disk)
  assert.equal(reloaded.read('new'), 'unfinished task')
  assert.equal(reloaded.read('chat'), 'follow-up')
  assert.equal(reloaded.read('chat::split'), 'independent follow-up')
  drafts.write('chat', '')
  assert.equal(createDraftStore(disk).read('chat'), '')
})

test('an acknowledgement from before iPhone sign-out cannot clear a new draft for the same account', () => {
  const disk = storage()
  const drafts = createDraftStore(disk, { accountScoped: true })
  drafts.setAccount('a')
  drafts.write('chat', 'same text')
  const sent = drafts.snapshot('chat')
  drafts.setAccount(null)
  drafts.setAccount('a')
  drafts.write('chat', 'same text')
  drafts.acknowledge('chat', sent)
  assert.equal(drafts.read('chat'), 'same text')
  assert.equal(disk.getItem('openremote-ios-draft:a:chat'), 'same text')
  drafts.acknowledge('chat', drafts.snapshot('chat'))
  assert.equal(drafts.read('chat'), '')
})

test('late acknowledgement clears only the sent revision, even if later text is identical', () => {
  const drafts = createDraftStore(storage())
  drafts.write('chat', 'send this')
  const sent = drafts.snapshot('chat')
  drafts.write('chat', 'a new thought')
  drafts.acknowledge('chat', sent)
  assert.equal(drafts.read('chat'), 'a new thought')
  drafts.write('chat', 'send this')
  drafts.acknowledge('chat', sent)
  assert.equal(drafts.read('chat'), 'send this')
  drafts.acknowledge('chat', drafts.snapshot('chat'))
  assert.equal(drafts.read('chat'), '')
})

test('denied storage keeps in-memory drafts and notifies subscribers', () => {
  const drafts = createDraftStore({ getItem() { throw Error() }, setItem() { throw Error() }, removeItem() { throw Error() } })
  let changes = 0
  const unsubscribe = drafts.subscribe(() => changes++)
  drafts.write('new', 'still typing')
  assert.equal(drafts.read('new'), 'still typing')
  assert.equal(changes, 1)
  unsubscribe()
  drafts.write('new', '')
  assert.equal(changes, 1)
})

test('words typed after a message while it was being sent stay, without the message', () => {
  const drafts = createDraftStore(storage())
  drafts.write('chat', 'fix the build')
  const sent = drafts.snapshot('chat')
  drafts.write('chat', 'fix the build and then the tests')
  drafts.acknowledge('chat', sent)
  assert.equal(drafts.read('chat'), 'and then the tests')
  // A word made longer is another message.
  drafts.write('chat', 'test')
  const word = drafts.snapshot('chat')
  drafts.write('chat', 'testing it now')
  drafts.acknowledge('chat', word)
  assert.equal(drafts.read('chat'), 'testing it now')
})

test('words typed while a chat was being made go on in that chat', () => {
  const drafts = createDraftStore(storage())
  drafts.write('new', 'plan the trip')
  const sent = drafts.snapshot('new')
  drafts.write('new', 'plan the trip\nand book it')
  drafts.acknowledge('new', sent)
  drafts.move('new', 'chat')
  assert.equal(drafts.read('chat'), 'and book it')
  assert.equal(drafts.read('new'), '')
  drafts.move('new', 'chat')
  assert.equal(drafts.read('chat'), 'and book it', 'nothing typed moves nothing')
})

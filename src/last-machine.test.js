import test from 'node:test'
import assert from 'node:assert/strict'
import { createLastMachine, openOnLast } from './last-machine.js'
import { openingChoices } from './new-chat-opening.js'

const store = () => {
  const kept = new Map()
  return { getItem: (key) => kept.get(key) ?? null, setItem: (key, value) => kept.set(key, value), removeItem: (key) => kept.delete(key) }
}
const HETZNER = { id: 'hetzner-1', name: 'hetzner-1' }

test('the last machine is kept until a chat starts on this computer', () => {
  const storage = store()
  const last = createLastMachine(() => storage)
  assert.equal(last.read(), null)
  last.remember({ ...HETZNER, online: true })
  assert.deepEqual(last.read(), HETZNER)
  last.remember(null)
  assert.equal(last.read(), null)
  storage.setItem('openremote-new-chat-machine', '{"id":4}')
  assert.equal(last.read(), null, 'a damaged value is no machine')
  assert.equal(createLastMachine(() => { throw new Error('no storage') }).read(), null)
})

test('a new chat opens on the last machine only while it can run there', () => {
  assert.equal(openOnLast(null, { answered: true, machines: [] }), null)
  assert.equal(openOnLast(HETZNER, { answered: false, machines: [] }), HETZNER, 'not known yet')
  assert.equal(openOnLast(HETZNER, { answered: true, machines: [{ id: 'hetzner-1', online: true }] }), HETZNER)
  assert.equal(openOnLast(HETZNER, { answered: true, machines: [{ id: 'hetzner-1', online: false }] }), null)
  assert.equal(openOnLast(HETZNER, { answered: true, machines: [] }), null)
})

test('the last machine gives way to whatever the person asked for', () => {
  const last = 'hetzner-1'
  assert.equal(openingChoices({ cloud: true, last }).target, last)
  assert.equal(openingChoices({ cloud: false, last }).target, null, 'Local is this computer')
  assert.equal(openingChoices({ cloud: true, last, origin: { target: null, projectId: 'rma', workspace: null } }).target, null, 'the chat they came from')
  assert.equal(openingChoices({ cloud: true, last, shortcut: { id: 'rma' } }).target, null, 'a project of this computer')
  assert.equal(openingChoices({ cloud: true, last, seed: { harness: 'codex' } }).target, null, 'a setup of this computer')
  assert.equal(openingChoices({ cloud: true, last, draft: { target: 'gpu-box' } }).target, 'gpu-box', 'the draft that waits')
})

import assert from 'node:assert/strict'
import test from 'node:test'
import { createDraftStore } from './composer-drafts.js'
import { createDraftChoices, draftApp, readChoices } from './draft-choices.js'

const storage = () => {
  const values = new Map()
  return {
    get length() { return values.size },
    key: (index) => [...values.keys()][index],
    getItem: (key) => values.get(key) ?? null,
    setItem: (key, value) => values.set(key, value),
    removeItem: (key) => values.delete(key),
  }
}
const CHOICES = {
  target: 'laptop', projectId: 'website', harness: 'codex', model: 'gpt', source: 'app', effort: 'high',
  permission: 'bypass_permissions', fast: true, account: { harness: 'codex', id: 'work', device: 'laptop' },
  accountPick: { key: '["laptop","codex"]', id: 'work' }, bot: { id: 'scout', name: 'Scout' },
}

test('a draft keeps every choice through a reload', () => {
  const disk = storage()
  createDraftChoices(createDraftStore(disk)).write('new', CHOICES)
  assert.deepEqual(createDraftChoices(createDraftStore(disk)).read('new'), CHOICES)
})

test('two panes keep their own choices, and an emptied draft keeps none', () => {
  const disk = storage()
  const choices = createDraftChoices(createDraftStore(disk))
  choices.write('new', CHOICES)
  choices.write('new::pane', { ...CHOICES, harness: 'pi' })
  assert.equal(choices.read('new::pane').harness, 'pi')
  choices.write('new', null)
  assert.equal(choices.read('new'), null)
  assert.equal(choices.read('new::pane').harness, 'pi')
  assert.equal(disk.length, 1)
})

test('a phone forgets the choices with the text when the account changes', () => {
  const drafts = createDraftStore(storage(), { accountScoped: true })
  const choices = createDraftChoices(drafts)
  drafts.setAccount('a')
  choices.write('new', CHOICES)
  drafts.setAccount('b')
  assert.equal(choices.read('new'), null)
})

test('a damaged record is repaired or dropped', () => {
  for (const stored of ['', 'nope{', 'null', '[]', '3']) assert.equal(readChoices(stored), null, stored)
  const read = readChoices('{"harness":7,"model":"m","fast":"yes","account":{"id":"x"},"bot":{},"accountPick":{"id":"x"}}')
  assert.deepEqual(read, {
    target: null, projectId: null, harness: null, model: 'm', source: null, effort: null, permission: null,
    fast: false, account: null, accountPick: null, bot: null,
  })
})

test('a sent draft leaves its choices only to words typed meanwhile', () => {
  const drafts = createDraftStore(storage())
  const choices = createDraftChoices(drafts)
  drafts.write('new', 'Task')
  choices.write('new', CHOICES)
  // The outbox takes the words at once (outbox.js), and more are typed before the chat is made.
  drafts.write('new', '')
  drafts.write('new', 'and one more thing')
  choices.sent('new')
  assert.equal(drafts.read('new'), 'and one more thing')
  assert.deepEqual(choices.read('new'), CHOICES)
  drafts.write('new', '')
  choices.sent('new')
  assert.equal(choices.read('new'), null)
  choices.sent('new')
  assert.equal(choices.read('new'), null)
})

test('a draft stays for the App it wants, until something is chosen on another', () => {
  assert.equal(draftApp({ wanted: 'codex', shown: 'claude' }), 'codex')
  assert.equal(draftApp({ wanted: 'codex', shown: 'claude', chosen: true }), 'claude')
  assert.equal(draftApp({ wanted: 'codex', shown: null, chosen: true }), 'codex')
  assert.equal(draftApp({ shown: 'claude' }), 'claude')
  assert.equal(draftApp({}), null)
})

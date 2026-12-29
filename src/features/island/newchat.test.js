import assert from 'node:assert/strict'
import { test } from 'node:test'
import { firstMessage, startChat, startPermission, submitChat } from './newchat.js'

function fakeApi({ failPrompt = false } = {}) {
  const calls = []
  return {
    calls,
    createSession: async (args) => { calls.push(['create', args]); return { id: 'c1' } },
    prompt: async (...args) => {
      calls.push(['prompt', ...args])
      if (failPrompt) throw new Error('refused')
    },
    models: async () => [{ id: 'm', reasoning_efforts: ['low', 'high'] }],
  }
}

const row = { id: 'claude', permission_modes: [] }
const newChats = {
  start: { mode: 'last', setupId: null, fixed: null, last: { harness: 'claude', model: 'm', effort: 'high' } },
  setups: [],
  permissions: { chosen: { app: 'claude', word: 'bypass_permissions', means: 'bypass_permissions' }, byApp: {} },
}

test('a chat is created with what new chats start with, then told the words', async () => {
  const api = fakeApi()
  const used = []
  assert.equal(await startChat(api, {
    harness: 'claude', workspace: '/srv/a', text: ' hi ', row, newChats, onCreated: (setup) => used.push(setup),
  }), 'c1')
  assert.deepEqual([used.length, used[0].harness, used[0].model, used[0].effort], [1, 'claude', 'm', 'high'])
  assert.deepEqual(api.calls[0], ['create', { harness: 'claude', workspace: '/srv/a', model: 'm', effort: 'high', permissionMode: undefined, endpointId: undefined }])
  assert.deepEqual(api.calls[1], ['prompt', 'c1', 'hi', [], [], { elsewhere: false }])
})

test("a chat in another Machine's folder starts there, with that Machine's models", async () => {
  const api = fakeApi()
  const asked = []
  api.models = async () => assert.fail('this Machine was asked')
  api.device = (id) => ({ models: async () => { asked.push(id); return [{ id: 'm', reasoning_efforts: ['high'] }] } })
  await startChat(api, { harness: 'claude', workspace: '/srv/a', machine: 'server', text: 'hi', row, newChats })
  assert.deepEqual(asked, ['server'])
  assert.deepEqual([api.calls[0][1].deviceId, api.calls[0][1].synced, api.calls[0][1].model], ['server', true, 'm'])
  assert.deepEqual(api.calls[1].at(-1), { elsewhere: true })
})

test("another App takes none of that App's model", async () => {
  const api = fakeApi()
  await startChat(api, { harness: 'codex', workspace: '/srv/a', text: 'hi', row: { id: 'codex' }, newChats })
  assert.equal(api.calls[0][1].model, undefined)
  assert.equal(api.calls[0][1].effort, undefined)
})

test('the permission chosen last goes to every App', async () => {
  const modes = ['manual', 'bypass_permissions'].map((w) => ({ w, l: w }))
  const codex = { id: 'codex', permission_modes: modes }
  const api = fakeApi()
  await startChat(api, { harness: 'codex', workspace: '/srv/a', text: 'hi', row: codex, newChats })
  assert.equal(api.calls[0][1].permissionMode, 'bypass_permissions')
  assert.equal(startPermission(codex, newChats), 'bypass_permissions', 'and the island says so')
  assert.equal(startPermission({ ...codex, id: 'claude' }, newChats), 'bypass_permissions')
})

test('a retry after the words were refused says them to the same chat', async () => {
  const api = fakeApi({ failPrompt: true })
  const error = await startChat(api, { harness: 'claude', workspace: '/srv/a', text: 'hi', row, newChats }).catch((e) => e)
  assert.equal(error.chatId, 'c1')
  const again = fakeApi()
  await startChat(again, { harness: 'claude', workspace: '/srv/a', text: 'hi', row, newChats, chatId: 'c1' })
  assert.deepEqual(again.calls.map((c) => c[0]), ['prompt'])
})

test('Enter without a folder asks for one first, and nothing is sent without words', async () => {
  const sent = []
  const start = async (folder) => { sent.push(folder) }
  let asked = 0
  const pick = async () => { asked += 1; return '/srv/picked' }
  await submitChat({ text: '  ', folder: null, pick, start })
  assert.equal(asked, 0)
  await submitChat({ text: 'go', folder: null, pick, start })
  await submitChat({ text: 'go', folder: '/srv/a', pick, start })
  await submitChat({ text: 'go', folder: null, pick: async () => null, start })
  assert.deepEqual(sent, ['/srv/picked', '/srv/a'])
  assert.equal(asked, 1)
})

test('a question about a file never goes without the file', () => {
  const file = { token: 't', name: 'notes.txt' }
  assert.deepEqual(firstMessage('hi', null, []), { text: 'hi', attachments: [] })
  // Still being read, or refused by the shell: nothing is sent.
  assert.equal(firstMessage('hi', file, []).error, 'The file is still being read. Try again in a moment.')
  assert.equal(firstMessage('hi', file, [], { problem: 'Too big.' }).error, 'Too big.')
  assert.match(firstMessage('hi', file, [{ status: 'pending' }]).error, /being prepared/)
  const ready = { id: 'a1', kind: 'document', status: 'ready', name: 'notes.txt', text: 'the words' }
  const made = firstMessage('hi', file, [ready])
  assert.match(made.text, /^hi/)
  assert.match(made.text, /the words/)
})

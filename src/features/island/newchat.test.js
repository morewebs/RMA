import assert from 'node:assert/strict'
import { test } from 'node:test'
import { firstMessage, startChat, submitChat } from './newchat.js'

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
const defaults = { harness: 'claude', model: 'm', efforts: { claude: 'high' }, permissions: {} }

test('a chat is created with the new-chat defaults, then told the words', async () => {
  const api = fakeApi()
  assert.equal(await startChat(api, { harness: 'claude', workspace: '/srv/a', text: ' hi ', row, defaults }), 'c1')
  assert.deepEqual(api.calls[0], ['create', { harness: 'claude', workspace: '/srv/a', model: 'm', effort: 'high', permissionMode: undefined }])
  assert.deepEqual(api.calls[1], ['prompt', 'c1', 'hi', [], []])
})

test("another App takes none of the default App's model", async () => {
  const api = fakeApi()
  await startChat(api, { harness: 'codex', workspace: '/srv/a', text: 'hi', row: { id: 'codex' }, defaults })
  assert.equal(api.calls[0][1].model, undefined)
  assert.equal(api.calls[0][1].effort, undefined)
})

test('a retry after the words were refused says them to the same chat', async () => {
  const api = fakeApi({ failPrompt: true })
  const error = await startChat(api, { harness: 'claude', workspace: '/srv/a', text: 'hi', row, defaults }).catch((e) => e)
  assert.equal(error.chatId, 'c1')
  const again = fakeApi()
  await startChat(again, { harness: 'claude', workspace: '/srv/a', text: 'hi', row, defaults, chatId: 'c1' })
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

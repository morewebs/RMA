import assert from 'node:assert/strict'
import test from 'node:test'
import { syncLocalChat } from './sync-chat.js'

test('moving a local chat syncs the existing session without creating another one', async () => {
  const api = { syncSession: async (id) => ({ id, executor: 'here' }) }
  const result = await syncLocalChat(api, 'local', assert.fail)
  assert.deepEqual(result, { id: 'local', executor: 'here' })
})

test('an unopened App history is adopted without copying or overriding settings, then synced by its RMA id', async () => {
  const native = 'a'.repeat(32)
  const steps = []
  const api = {
    async call(method, path, body) {
      assert.equal(method, 'POST')
      assert.equal(path, `/native-chats/${native}/continue`)
      assert.equal(body.copy, false)
      assert.deepEqual(body.picked, [])
      return { id: 'adopted' }
    },
    async syncSession(id) {
      steps.push(['sync', id])
      throw new Error('Cloud unavailable')
    },
  }
  await assert.rejects(syncLocalChat(api, 'native-' + native, ({ id }) => steps.push(['keep', id])), /Cloud unavailable/)
  assert.deepEqual(steps, [['keep', 'adopted'], ['sync', 'adopted']])
})

import assert from 'node:assert/strict'
import test from 'node:test'
import { createMachineMcpClient } from './client.js'

function fake(answer = {}) {
  const calls = []
  return { calls, client: createMachineMcpClient({ call: async (method, path, body) => { calls.push([method, path, body]); return answer } }) }
}

test('requests follow the daemon contract, with ids kept inside their segment', async () => {
  const { calls, client } = fake({ id: 'a 1', undo: 'undone' })
  await client.turnOn(true)
  await client.change({ start_in: null })
  await client.disconnect('c/1')
  await client.stop('../x')
  assert.equal((await client.undo('a 1')).undo, 'undone', 'the entry comes back as it is now')
  assert.deepEqual(calls, [
    ['POST', '/machine-mcp/turn-on', { allow_cloud_features: true }],
    ['PUT', '/machine-mcp/settings', { start_in: null }],
    ['POST', '/machine-mcp/agents/disconnect', { client_id: 'c/1' }],
    ['POST', '/machine-mcp/tasks/..%2Fx/stop', {}],
    ['POST', '/machine-mcp/activity/a%201/undo', {}],
  ])
  assert.throws(() => client.stop(''), /needs an id/)
})

test('stopping everything fails when something is left running', async () => {
  await assert.rejects(fake({ stopped: false }).client.stopAll(), (error) => error.code === 'some_still_running')
  await fake({ stopped: true }).client.stopAll()
})

test('an answer that is not Machine MCP settings is refused, not shown as off', async () => {
  await assert.rejects(fake({ ok: true }).client.read({ limit: 30 }), /cannot read/)
  await assert.rejects(fake({}).client.entry('a'), /cannot read/)
})

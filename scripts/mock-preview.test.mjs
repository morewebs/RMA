import test from 'node:test'
import assert from 'node:assert/strict'
import { createServer } from 'node:http'
import { createMockBackend } from './mock-preview/backend.mjs'
import { DaemonApi } from '../src/api/daemon.js'
import { createMachineMcpClient } from '../src/features/machine-mcp/client.js'
import { parseDiff } from '../src/features/machine-mcp/diff.js'

async function fixture(t) {
  const backend = createMockBackend()
  const server = createServer(backend.handle)
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve))
  t.after(() => { backend.close(); server.closeAllConnections(); server.close() })
  const origin = `http://127.0.0.1:${server.address().port}`
  return { backend, origin, api: new DaemonApi(origin, 'mock-preview') }
}

test('mock backend satisfies the real console boot and model clients', async t => {
  const { api } = await fixture(t)
  assert.equal((await api.health()).ok, true)
  assert.ok((await api.capabilities()).harnesses.some(h => h.available))
  assert.ok((await api.sessions()).length > 0)
  assert.ok((await api.projects()).length > 0)
  assert.ok(Array.isArray(await api.machines()))
  assert.ok(Array.isArray(await api.mcpServers()))
  assert.ok(Array.isArray(await api.automations()))
  assert.ok((await api.models('claude')).some(m => m.is_default))
  assert.ok(Array.isArray((await api.plugins()).installed))
  assert.ok((await api.plugins()).builtin.length > 0)
  assert.ok(Array.isArray((await api.agentSettings()).harnesses))
  assert.ok(Array.isArray((await api.fsDirs()).dirs))
  await api.setAgentSettings({ max_depth: 3 })
  assert.equal((await api.agentSettings()).max_depth, 3)
})

test('chat mutations and SSE work without an agent, with state reset between scenarios', async t => {
  const { api, origin } = await fixture(t)
  const chat = await api.createSession({ harness: 'claude', workspace: '/preview/openremote' })
  const events = []
  const stop = api.events(chat.id, { onEvent: event => events.push(event) })
  t.after(stop)
  await api.prompt(chat.id, 'Test the composer')
  const until = Date.now() + 3000
  while (!events.some(e => e.type === 'message.added' && e.message.role === 'assistant') && Date.now() < until) {
    await new Promise(resolve => setTimeout(resolve, 20))
  }
  assert.ok(events.some(e => e.type === 'message.added' && e.message.text === 'Test the composer'))
  assert.ok(events.some(e => e.type === 'message.added' && e.message.role === 'assistant'))
  await api.rename(chat.id, 'Renamed preview')
  assert.equal((await api.session(chat.id)).title, 'Renamed preview')
  await api.deleteSession(chat.id)
  assert.ok(!(await api.sessions()).some(s => s.id === chat.id))
  const reset = await fetch(`${origin}/__preview/reset`, { method: 'POST', body: JSON.stringify({ scenario: 'empty' }) })
  assert.equal(reset.status, 200)
  assert.deepEqual(await api.sessions(), [])
  assert.deepEqual(await api.projects(), [])
})

test('unsupported routes fail explicitly and scenarios recover cleanly', async t => {
  const { api, origin } = await fixture(t)
  assert.equal((await fetch(`${origin}/not-implemented`)).status, 501)
  await fetch(`${origin}/__preview/reset`, { method: 'POST', body: JSON.stringify({ scenario: 'error' }) })
  await assert.rejects(api.health(), /Simulated/)
  await fetch(`${origin}/__preview/reset`, { method: 'POST', body: JSON.stringify({ scenario: 'default' }) })
  assert.equal((await api.health()).ok, true)
})

test('the Cloud scenario carries a large team and every Teams route the page uses', async t => {
  const { api, origin } = await fixture(t)
  await fetch(`${origin}/__preview/reset`, { method: 'POST', body: JSON.stringify({ scenario: 'cloud' }) })
  const teams = (method, path, body) => api.call(method, '/cloud/teams' + path, body)
  const list = await teams('GET', '')
  assert.deepEqual(list.teams.map(({ id }) => id), ['product', 'design', 'research'])
  assert.deepEqual(list.invites.map(({ team_id }) => team_id), ['support'])
  assert.deepEqual(list.joinable.map(({ id }) => id), ['platform'])

  const product = await teams('GET', '/product')
  assert.equal(product.members.length, 300)
  assert.equal(product.invites.length, 40)
  assert.ok(product.apps.length > 0)
  assert.equal(new Set(product.members.map(({ email }) => email)).size, 300)

  const sent = await teams('POST', '/product/invites', { emails: ['a@example.test', 'A@example.test', 'nope', 'sam.rivera@example.test'], role: 'member' })
  assert.equal(sent.invites.length, 1)
  assert.deepEqual(sent.skipped.map(({ reason }) => reason).sort(), ['already_member', 'invalid_email'])

  // Renewing sends an invited address again: a new id and code replace the old ones.
  const before = (await teams('GET', '/product')).invites.filter(({ email }) => email === 'a@example.test')
  const renewed = await teams('POST', '/product/invites', { emails: ['a@example.test'], role: 'member' })
  const now = (await teams('GET', '/product')).invites.filter(({ email }) => email === 'a@example.test')
  assert.equal(now.length, 1)
  assert.notEqual(now[0].id, before[0].id)
  assert.equal(renewed.invites[0].id, now[0].id)
  assert.ok(renewed.invites[0].code)

  const batch = await teams('PATCH', '/product/members', { account_ids: ['preview-10', 'preview-11'], role: 'viewer' })
  assert.deepEqual(batch.changed, ['preview-10', 'preview-11'])
  const removed = await teams('PATCH', '/product/members', { account_ids: ['preview-account', 'preview-12'], invite_ids: ['preview-invite-0'], remove: true })
  assert.deepEqual(removed.changed, ['preview-12', 'preview-invite-0'])
  assert.deepEqual(removed.skipped, [{ id: 'preview-account', reason: 'forbidden' }])

  await teams('PUT', '/product/apps/grok', { method: 'personal', note: 'Optional.', url: null })
  assert.ok((await teams('GET', '/product')).apps.some(({ app }) => app === 'grok'))
  assert.equal(await teams('DELETE', '/product/apps/grok'), null)

  await teams('POST', '/invites/accept', { invite_id: list.invites[0].id })
  await teams('POST', '/invites/accept', { team_id: 'platform' })
  const after = await teams('GET', '')
  assert.deepEqual(after.teams.map(({ id }) => id).sort(), ['design', 'platform', 'product', 'research', 'support'])
  assert.deepEqual([after.invites.length, after.joinable.length], [0, 0])

  await assert.rejects(teams('DELETE', '/design/members/preview-ria'), (error) => error.status === 409 && error.code === 'last_owner')
  // The Cloud's own limits, so the preview cannot hide an oversized request.
  const many = Array.from({ length: 501 }, (_, i) => `preview-${i}`)
  await assert.rejects(teams('PATCH', '/product/members', { account_ids: many, role: 'member' }), (error) => error.status === 400 && error.code === 'invalid_batch')
  const emails = Array.from({ length: 201 }, (_, i) => `p${i}@example.test`)
  await assert.rejects(teams('POST', '/product/invites', { emails, role: 'member' }), (error) => error.status === 400 && error.code === 'batch_too_large')
})


test('the showcase has one workflow across chats and the bot workspace', async t => {
  const { api, origin } = await fixture(t)
  const reset = await fetch(origin + '/__preview/reset', {
    method: 'POST', body: JSON.stringify({ scenario: 'showcase' }),
  })
  assert.equal(reset.status, 200)
  const chats = await api.sessions()
  assert.ok(chats.some(chat => chat.status === 'running'))
  const parser = chats.find(chat => chat.id === 'parser-review')
  assert.equal(parser.attention.kind, 'approval')
  const requested = parser.events.find(event => event.type === 'decision.requested')
  assert.match(requested.decision.harness_request.input.command, /^git commit /)
  const { bots } = await api.call('GET', '/bots?include=full')
  assert.equal(bots[0].threads[0].status, 'needs_you')
  assert.equal(bots[0].automations[0].schedule_or_event, 'pull_request.opened')
})

test('Machine MCP answers every route its page uses, through the page’s own client', async t => {
  const { api, origin } = await fixture(t)
  const client = createMachineMcpClient(api)
  const reset = machine_mcp => fetch(`${origin}/__preview/reset`, { method: 'POST', body: JSON.stringify({ scenario: 'cloud', machine_mcp }) })
  const read = () => client.read({ limit: 30 })
  assert.equal((await reset('nonsense')).status, 400)

  await reset('e2ee')
  assert.equal((await read()).enabled, false)
  await assert.rejects(client.turnOn(false), error => error.status === 409 && error.code === 'cloud_features_required')
  await client.turnOn(true)
  assert.match((await read()).link, /^https:.*\/mcp\/mcp_/)

  await reset('on')
  const before = await read()
  assert.deepEqual(before.agents.map(({ name }) => name), ['Claude', 'ChatGPT'])
  const edit = before.activity.find(({ tool }) => tool === 'Edit')
  assert.deepEqual([edit.undo, edit.diff], ['available', ''], 'the list leaves the diff to the entry')
  const rows = parseDiff((await client.entry(edit.id)).diff)
  assert.deepEqual([rows.filter(({ kind }) => kind === 'add').length, rows.filter(({ kind }) => kind === 'del').length], [edit.added, edit.removed])
  assert.equal((await client.undo(edit.id)).undo, 'undone')
  assert.equal((await client.entry(edit.id)).undo, 'undone')
  await assert.rejects(client.undo('a2'), error => error.code === 'changed_since')

  await client.stop('task-dev')
  await client.disconnect('client-chatgpt')
  await client.change({ access: 'read', start_in: 'D:\\work' })
  await client.newLink()
  const after = await read()
  assert.deepEqual(after.tasks, [], 'only running commands are listed')
  await assert.rejects(client.stop('task-dev'), error => error.code === 'not_running')
  assert.equal(after.activity.find(({ taskId }) => taskId === 'task-dev').status, 'stopped')
  assert.deepEqual([after.access, after.startIn], ['read', 'D:\\work'])
  assert.notEqual(after.link, before.link)
  await client.change({ start_in: null })
  await client.turnOff()
  assert.deepEqual([(await read()).enabled, (await read()).startIn], [false, null])

  await reset('offline')
  assert.equal((await read()).agentsError, 'cloud_unreachable')
  await assert.rejects(client.newLink(), error => error.code === 'cloud_unreachable')
  await client.stopAll()
  assert.deepEqual([(await read()).enabled, (await read()).link], [false, null], 'the old link goes before the new one is made')

  await reset('expired')
  assert.equal((await read()).agentsError, 'signed_out')
  await assert.rejects(client.newLink(), error => error.code === 'signed_out')
  assert.ok((await read()).link, 'without a sign-in the old link stays')
  assert.equal((await api.cloud()).sign_in_pending, false)
  assert.equal((await api.cloudSignIn({ open: true })).sign_in_revision, 0)
  assert.equal((await api.cloud()).sign_in_pending, true)
  assert.equal((await api.cloudSignInCancel()).sign_in_pending, false)
  await reset('agents_error')
  assert.equal((await read()).agentsError, 'cloud_unreachable')
  await reset('stuck')
  await assert.rejects(client.stop('task-left'), error => error.status === 409 && error.code === 'still_running')
  await assert.rejects(client.stopAll(), error => error.code === 'some_still_running')
  assert.deepEqual((await read()).tasks.map(({ id }) => id), ['task-left'], 'the rest was stopped')
  await reset('signed_out')
  const left = await read()
  assert.equal(left.enabled, false)
  assert.ok(left.tasks.some(({ id }) => id === 'task-left'))
  await client.stopAll()
  assert.deepEqual((await read()).tasks, [])
  await reset('gone')
  assert.equal((await read()).link, null)
  await client.turnOn(false)
  assert.ok((await read()).link)
  await reset('gateway_too_old')
  await assert.rejects(client.turnOn(false), error => error.code === 'gateway_too_old')
})

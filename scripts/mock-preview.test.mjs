import test from 'node:test'
import assert from 'node:assert/strict'
import { createGithubClient } from '../src/issues.js'
import { createServer } from 'node:http'
import { createMockBackend } from './mock-preview/backend.mjs'
import { DaemonApi } from '../src/api/daemon.js'
import { CHATGPT_PLAN, accountSupport, codexSignInChoices, createNamedAppAccount, relayAppAccountSignIn } from '../src/app-accounts.js'
import { readCodexSignIn } from '../src/signin-words.js'
import { forkBeforeMessage } from '../src/turn-revert.js'
import { createMachineMcpClient } from '../src/features/machine-mcp/client.js'
import { actOnShared, sharedChat, sharedPage, sharesAnswer, wholeShared } from '../src/state/shared-chat.js'
import { parseDiff } from '../src/features/machine-mcp/diff.js'

async function fixture(t, options) {
  const backend = createMockBackend(options)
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
  const chat = await api.createSession({ harness: 'claude', workspace: '/preview/rma' })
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

test('a fork and an App switch keep the permission of the chat', async t => {
  const { api } = await fixture(t)
  const chat = await api.createSession({ harness: 'claude', workspace: '/preview/rma', permissionMode: 'bypass_permissions' })
  await api.prompt(chat.id, 'First')
  const events = []
  t.after(api.events(chat.id, { onEvent: event => events.push(event) }))
  const until = Date.now() + 3000
  while (!events.some(e => e.type === 'message.added' && e.message.role === 'assistant') && Date.now() < until) {
    await new Promise(resolve => setTimeout(resolve, 20))
  }
  const asked = events.find(e => e.type === 'message.added' && e.message.role === 'user').message.id
  const forked = await forkBeforeMessage(api, chat.id, asked, { exclusive: false })
  assert.equal(forked.copied_messages, 1)
  assert.equal(forked.session.permission_mode, 'bypass_permissions')
  assert.notEqual(forked.session.id, chat.id)
  assert.ok((await api.sessions()).some(s => s.id === forked.session.id))
  const moved = await api.switchChatApp(forked.session.id, 'claude', 'opencode')
  assert.equal(moved.permission_mode, 'bypass_permissions')
})

test('unsupported routes fail explicitly and scenarios recover cleanly', async t => {
  const { api, origin } = await fixture(t)
  assert.equal((await fetch(`${origin}/not-implemented`)).status, 501)
  await fetch(`${origin}/__preview/reset`, { method: 'POST', body: JSON.stringify({ scenario: 'error' }) })
  await assert.rejects(api.health(), /Simulated/)
  await fetch(`${origin}/__preview/reset`, { method: 'POST', body: JSON.stringify({ scenario: 'default' }) })
  assert.equal((await api.health()).ok, true)
})

test('the Cloud scenario shares chats: a list, live pages, a computer that is off, and a copy to carry on with', async t => {
  const { api, origin } = await fixture(t)
  await fetch(`${origin}/__preview/reset`, { method: 'POST', body: JSON.stringify({ scenario: 'cloud' }) })
  const list = async () => sharesAnswer(await api.call('GET', '/cloud/teams/product/shares'))
  const ask = (share) => (question) => api.call('POST', '/cloud/shared-chats/ask', { team: 'product', share: share.id, key: share.key, question })
  const [handed, busy, , off] = await list()
  assert.equal(busy.working, true)
  const live = await ask(busy)({ q: 'read' })
  assert.ok(live.before > 0)
  assert.equal((await wholeShared(ask(busy), live))[0].seq, 1)
  assert.ok((await ask(busy)({ q: 'read', from: live.next, wait: true, working: true })).events.length)
  await assert.rejects(ask(off)({ q: 'read' }), (error) => error.status === 503 && error.code === 'share_offline')

  // The one that is handed over waits for an answer, and an act is done once.
  const act = (question) => api.call('POST', '/cloud/shared-chats/act', { team: 'product', share: handed.id, key: handed.key, question })
  const page = async () => sharedPage(await ask(handed)({ q: 'read' }))
  const now = async () => sharedChat(handed, await page())
  assert.equal(handed.can_reply && handed.waiting, true)
  const first = await now()
  assert.deepEqual([first.status, first.handed, first.pendingDecisionId], ['waiting', true, 'preview-decision'])
  const answers = { ask: ask(handed), act, word: () => 'an old word' }
  await actOnShared(answers, { do: 'answer', decision: 'preview-decision', choice: 'allow' }, { requestId: 'one' })
  for (let i = 0; i < 2; i += 1) await actOnShared(answers, { do: 'queue', text: 'Then write the notes.' }, { requestId: 'two' })
  const then = await now()
  assert.equal(then.status, 'running')
  assert.equal(then.timeline.find(({ kind }) => kind === 'decision').answeredBy, 'alex@example.test')
  assert.deepEqual(then.queue.map(({ text, by }) => [text, by]), [['Then write the notes.', 'alex@example.test']])
  await assert.rejects(api.call('POST', '/cloud/shared-chats/act', { team: 'product', share: busy.id, key: busy.key, question: {} }), (error) => error.code === 'cannot_reply')

  const [chat] = await api.sessions()
  assert.equal((await api.call('GET', `/sessions/${chat.id}/share`)).share, null)
  const { share } = await api.call('POST', `/sessions/${chat.id}/share`, { team_id: 'product' })
  assert.equal(share.team_name, 'Product Team')
  assert.deepEqual(share.hands, [])
  const more = (await api.call('POST', `/sessions/${chat.id}/share`, { team_id: 'product', hands: ['preview-0', 'nobody'] })).share
  assert.deepEqual([more.id, more.hands.map(({ account_id }) => account_id)], [share.id, ['preview-0']])
  assert.ok((await list()).find(({ id }) => id === share.id).mine)
  await api.call('DELETE', `/sessions/${chat.id}/share`)
  assert.ok(!(await list()).some(({ id }) => id === share.id))

  const copy = await api.call('POST', '/sessions/from-shared', { harness: 'claude', title: busy.title, from: busy.email, messages: [{ role: 'user', text: 'Hello' }] })
  assert.equal(copy.status, 'stopped')
  assert.ok((await api.sessions()).some(({ id }) => id === copy.id))
})

test('the Cloud scenario carries a large team and every Teams route the page uses', async t => {
  const { api, origin } = await fixture(t)
  await fetch(`${origin}/__preview/reset`, { method: 'POST', body: JSON.stringify({ scenario: 'cloud' }) })
  const teams = (method, path, body) => api.call(method, '/cloud/teams' + path, body)
  const list = await teams('GET', '')
  // Its id is a real one, so an address can name it.
  const small = '5b0c3a52-7f3e-4c0e-9d55-2f6a1c9e8b10'
  assert.deepEqual(list.teams.map(({ id }) => id), ['product', 'design', 'research', small])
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

  // Inviting an address again keeps its invitation, so an email already sent still works.
  const before = (await teams('GET', '/product')).invites.filter(({ email }) => email === 'a@example.test')
  const renewed = await teams('POST', '/product/invites', { emails: ['a@example.test'], role: 'member' })
  const now = (await teams('GET', '/product')).invites.filter(({ email }) => email === 'a@example.test')
  assert.equal(now.length, 1)
  assert.equal(now[0].id, before[0].id)
  assert.equal(renewed.invites[0].id, now[0].id)
  assert.equal(renewed.invites[0].code, sent.invites[0].code)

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
  assert.deepEqual(after.teams.map(({ id }) => id).sort(), [small, 'design', 'platform', 'product', 'research', 'support'])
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

test('the sidebar scenario times what the user sends apart from what a chat does', async t => {
  const { api, origin } = await fixture(t, { scenario: 'sidebar' })
  const before = await api.sessions()
  const times = before.map(chat => chat.created_at)
  assert.deepEqual(times, [...times].sort((a, b) => b - a))
  assert.equal(new Set(times).size, before.length, 'no two chats were created together')
  await api.prompt('store-cart', 'Try it with an expired session')
  const ask = body => fetch(`${origin}/__preview/approval`, { method: 'POST', body: JSON.stringify(body) })
  assert.equal((await ask({ chat: 'atlas-search' })).status, 200)
  assert.equal((await ask({ chat: 'nobody' })).status, 404)
  const after = Object.fromEntries((await api.sessions()).map(chat => [chat.id, chat]))
  assert.ok(after['store-cart'].last_prompt_at > 0)
  assert.equal(after['atlas-search'].attention.kind, 'approval')
  assert.equal(after['atlas-search'].last_prompt_at, undefined, 'an approval is not something the user sent')
})

// ---- the `models` scenario ----

const MODELS = { scenario: 'models', checkMs: 50, signInMs: 60_000 }

async function until(read, done) {
  const end = Date.now() + 3000
  for (;;) {
    const value = await read()
    if (done(value)) return value
    assert.ok(Date.now() < end, 'the preview never got there')
    await new Promise(resolve => setTimeout(resolve, 10))
  }
}
async function check(api, options) {
  const { check_id: id } = await api.startConnectionCheck(options)
  const answer = await until(() => api.connectionCheck(id), ({ done }) => done)
  return { id, ...answer, states: answer.steps.map(({ state }) => state) }
}

test('the models scenario shows a source in every state', async t => {
  const { api } = await fixture(t, MODELS)
  const apps = (await api.capabilities()).harnesses
  assert.deepEqual(apps.map(({ id }) => id), ['claude', 'codex', 'opencode', 'kilo', 'pi', 'freehand'])
  const { connections, chatgpt_sharing: sharing } = await api.connections()
  assert.deepEqual(connections.map(({ kind }) => kind), ['chatgpt', 'server', 'server', 'server'])
  assert.equal(sharing.on, true)
  const states = new Set(connections.flatMap(({ apps }) => Object.values(apps).map(({ state }) => state)))
  assert.deepEqual([...states].sort(), ['failed', 'ready', 'translated', 'unsupported', 'untested'])
  const [plan] = connections
  assert.deepEqual(Object.keys(plan.apps).filter((id) => plan.apps[id].enabled), ['codex'])
  assert.deepEqual((await api.detectConnections()).servers.map(({ name }) => name), ['Ollama'])
  assert.deepEqual((await api.modelDefaults()).speech_to_text, { connection_id: 'whisper', model: 'whisper-1' })
})

test('a check advances step by step and names the step that failed', async t => {
  const { api } = await fixture(t, { ...MODELS, checkMs: 500 })
  const { check_id: id } = await api.startConnectionCheck({ address: 'localhost:11434' })
  const first = await api.connectionCheck(id)
  assert.deepEqual([first.done, first.draft, first.steps[0].state], [false, null, 'running'])
  await assert.rejects(api.saveConnection({ checkId: id, name: 'Too soon' }), (error) => error.status === 409)
  const seen = []
  await until(() => api.connectionCheck(id), ({ steps, done }) => {
    seen.push(steps.filter(({ state }) => state === 'ok').length)
    return done
  })
  assert.deepEqual(seen, [...seen].sort((a, b) => a - b))
  assert.ok(new Set(seen).size > 2)

  const failed = async (address) => (await check(api, { address })).steps.find(({ state }) => state === 'failed')?.id
  assert.equal(await failed('http://offline:4000'), 'reach')
  assert.equal(await failed('http://badkey:4000'), 'key')
  assert.equal(await failed('http://nomodels:4000'), 'models')
  assert.equal(await failed('http://noreply:4000'), 'reply')
  assert.equal(await failed('http://notools:4000'), 'tools')
  const voice = await check(api, { address: 'http://whisper:9000' })
  assert.deepEqual(voice.states, ['ok', 'ok', 'ok', 'skipped', 'skipped'])
  assert.equal((await check(api, { address: 'http://manymodels:4000' })).draft.models.length, 300)
})

test('one model that fails its own test leaves its server working', async t => {
  const { api } = await fixture(t, MODELS)
  const mine = async () => (await api.connections()).connections.find((c) => c.id === 'my-server')
  const before = await mine()
  const { steps } = await check(api, { connectionId: 'my-server', model: 'mistral-small' })
  assert.equal(steps.find(({ state }) => state === 'failed')?.id, 'reply')
  await check(api, { connectionId: 'my-server', model: 'qwen3-32b' })
  const after = await mine()
  assert.equal(after.last_check.ok, true)
  assert.equal(after.apps.claude.state, before.apps.claude.state)
  assert.deepEqual(after.models.filter((m) => m.tested).map((m) => m.id), ['qwen3-coder-30b', 'qwen3-32b'])
})

test('a checked server is saved once, never with its key, and can be changed and removed', async t => {
  const { api } = await fixture(t, MODELS)
  const { id, draft } = await check(api, { address: ' http://localhost:11434/v1/chat/completions ', key: 'Bearer sample-secret\n' })
  assert.equal(draft.base_url, 'http://localhost:11434/v1')
  assert.equal(draft.has_key, true)
  assert.equal(draft.id, undefined)
  const saved = await api.saveConnection({ checkId: id, name: 'Ollama', requestId: 'one' })
  assert.equal((await api.saveConnection({ checkId: id, name: 'Ollama', requestId: 'one' })).id, saved.id)
  assert.ok(!JSON.stringify([draft, saved, await api.connections()]).includes('sample-secret'))
  assert.deepEqual((await api.detectConnections()).servers, [])

  assert.equal((await api.updateConnection(saved.id, { name: 'Mine', apps: { opencode: { is_default: true } } })).apps.opencode.is_default, true)
  assert.equal((await api.createSession({ harness: 'opencode', workspace: '/preview/rma' })).endpoint_id, saved.id)
  assert.equal((await api.updateConnection(saved.id, { apps: { opencode: { enabled: false } } })).apps.opencode.is_default, false)
  await assert.rejects(api.updateConnection('chatgpt-personal', { apps: { codex: { is_default: true } } }), (error) => error.status === 409)
  await api.removeConnection(saved.id)
  assert.ok(!(await api.connections()).connections.some((c) => c.id === saved.id))
})

test('a failed server is kept but not usable, unless the person uses it anyway', async t => {
  const { api } = await fixture(t, MODELS)
  const kept = await check(api, { address: 'http://notools:8000' })
  const saved = await api.saveConnection({ checkId: kept.id, name: 'Small' })
  assert.equal(saved.apps.claude.state, 'failed')
  await assert.rejects(api.createSession({ harness: 'claude', workspace: '/preview/rma', endpointId: saved.id }), /can't edit files/)
  const again = await check(api, { address: 'http://notools:8000' })
  const used = await api.saveConnection({ checkId: again.id, name: 'Small too', useAnyway: true })
  assert.equal(used.apps.claude.state, 'untested')
  const chat = await api.createSession({ harness: 'claude', workspace: '/preview/rma', endpointId: used.id })
  assert.equal(chat.endpoint_id, used.id)
  // A reply shows that the model answers, not that its tools work.
  await api.prompt(chat.id, 'Hello')
  await until(() => api.session(chat.id), ({ status }) => status === 'idle')
  const after = (await api.connections()).connections.find((c) => c.id === used.id)
  assert.equal(after.apps.claude.state, 'untested')
  assert.ok(after.models.some((m) => m.tested))

  const refused = await check(api, { address: 'http://badkey:8000' })
  const locked = await api.saveConnection({ checkId: refused.id, name: 'Locked' })
  await api.setConnectionKey(locked.id, 'another-key')
  assert.equal((await check(api, { connectionId: locked.id })).steps.at(-1).state, 'ok')
  assert.equal((await api.connections()).connections.find((c) => c.id === locked.id).last_check.ok, true)
})

test('a chat keeps its source and model together, and says when the source is gone', async t => {
  const { api } = await fixture(t, MODELS)
  const chat = await api.createSession({ harness: 'pi', workspace: '/preview/rma' })
  assert.equal(chat.endpoint_id, 'my-server', "Pi's default is used")
  const own = await api.createSession({ harness: 'pi', workspace: '/preview/rma', endpointId: 'app', model: 'openai/gpt-5.5' })
  assert.deepEqual([own.endpoint_id, own.model], [undefined, 'openai/gpt-5.5'])

  const moved = await api.setSessionEndpoint(own.id, 'my-server', 'qwen3-32b')
  assert.deepEqual([moved.endpoint_id, moved.model], ['my-server', 'qwen3-32b'])
  await api.prompt(own.id, 'Hello')
  const answered = await until(() => api.session(own.id), ({ status }) => status === 'idle')
  assert.match(answered.events.findLast((e) => e.type === 'message.added').message.text, /Qwen3 32B through My server/)
  assert.equal((await api.connections()).connections.find((c) => c.id === 'my-server').models.find((m) => m.id === 'qwen3-32b').tested, true)

  await api.updateConnection('my-server', { enabled: false })
  await assert.rejects(api.prompt(own.id, 'Hello again'), /My server is turned off/)
  await assert.rejects(api.prompt('offline-chat', 'Hello'), /GPU box isn't answering/)
  await assert.rejects(api.prompt('removed-chat', 'Hello'), /Old laptop was removed/)
  const back = await api.setSessionEndpoint(own.id, 'app', 'openai/gpt-5.5')
  assert.deepEqual([back.endpoint_id, back.model], [undefined, 'openai/gpt-5.5'])
})

test('the older endpoint routes read and change the same connections', async t => {
  const { api } = await fixture(t, MODELS)
  assert.deepEqual((await api.modelEndpoints({ harness: 'claude' })).map(({ id }) => id), ['my-server', 'gpu-box'])
  assert.equal((await api.endpointModels('my-server')).length, 12)
  await assert.rejects(api.endpointModels('gpu-box'), (error) => error.status === 502)
  const added = await api.saveEndpoint({ harness: 'claude', name: 'Gateway', baseUrl: 'http://localhost:5000', authKind: 'bearer', key: 'sample-secret' })
  assert.equal(added.has_key, true)
  assert.ok(!JSON.stringify(added).includes('sample-secret'))
  const entry = (await api.connections()).connections.find((c) => c.id === added.id)
  assert.deepEqual(Object.keys(entry.apps).filter((id) => entry.apps[id].enabled), ['claude'])
  await api.setDefaultEndpoint('claude', added.id)
  assert.equal((await api.connections()).connections.find((c) => c.id === added.id).apps.claude.is_default, true)
  await api.setDefaultEndpoint('claude')
  assert.ok((await api.modelEndpoints({ harness: 'claude' })).every((e) => !e.is_default))
  await api.removeEndpoint(added.id)
  assert.ok(!(await api.connections()).connections.some((c) => c.id === added.id))
})

test('voice defaults change, a plugin choice beats them, and none is a named refusal', async t => {
  const { api } = await fixture(t, MODELS)
  const transcribe = () => api.call('POST', '/plugins/dictation/transcribe', { audio: 'AAAA', mime: 'audio/webm' })
  assert.equal((await transcribe()).model, 'whisper-1')
  const large = { connection_id: 'whisper', model: 'whisper-large-v3' }
  assert.deepEqual((await api.setModelDefault('speech_to_text', large, { plugin: 'dictation' })).plugins, { dictation: { speech_to_text: large } })
  assert.equal((await transcribe()).model, 'whisper-large-v3')
  await api.setModelDefault('speech_to_text', null, { plugin: 'dictation' })
  await api.setModelDefault('speech_to_text', null)
  await assert.rejects(transcribe(), (error) => error.status === 409 && error.code === 'no_model')
  await assert.rejects(api.setModelDefault('text_to_speech', large), (error) => error.status === 400)
  await api.setModelDefault('text_to_speech', { connection_id: 'whisper', model: 'kokoro' })
  const spoken = await api.call('POST', '/plugins/dictation/speak', { text: 'Hello' })
  assert.equal(spoken.mime, 'audio/wav')
  assert.equal(Buffer.from(spoken.audio, 'base64').toString('latin1', 0, 4), 'RIFF')
})

test("Dictation's old server is offered to Models, and moves once after a click", async t => {
  const { api } = await fixture(t, MODELS)
  const [offer] = (await api.voiceMoves()).offers
  assert.equal(offer.plugin, 'dictation')
  const before = (await api.connections()).connections.length
  const { connection, defaults } = await api.moveVoiceServer(offer.plugin, { requestId: 'move-1' })
  assert.equal(connection.name, 'Dictation server')
  assert.deepEqual(defaults.plugins.dictation.speech_to_text, { connection_id: connection.id, model: offer.model })
  // Asked again after a lost answer, it is the same move.
  assert.equal((await api.moveVoiceServer(offer.plugin, { requestId: 'move-1' })).connection.id, connection.id)
  assert.equal((await api.connections()).connections.length, before + 1)
  assert.deepEqual((await api.voiceMoves()).offers, [])
  await assert.rejects(api.moveVoiceServer(offer.plugin), (error) => error.status === 409)
  assert.equal((await api.pluginVoiceModel('dictation', 'speech_to_text')).model, offer.model)
  await assert.rejects(api.pluginVoiceModel('dictation', 'text_to_speech'), (error) => error.code === 'no_model')
})

test('a ChatGPT plan sign-in gives the real relay its page and adds one connection', async t => {
  const { api, origin } = await fixture(t, { ...MODELS, scenario: 'default' })
  const codex = (await api.capabilities()).harnesses.find(({ id }) => id === 'codex')
  assert.ok(codexSignInChoices(codex.sign_in_methods, { browserHere: true, allowNamedAccounts: true }).includes(CHATGPT_PLAN))
  const account = await createNamedAppAccount(api, 'codex', 'Personal')
  let allowed = false
  const beats = []
  const relay = relayAppAccountSignIn(api, 'codex', account.id, (view) => {
    beats.push(view)
    if (allowed || !readCodexSignIn(view.lines, CHATGPT_PLAN).address) return
    allowed = true
    void fetch(`${origin}/__preview/signin`, { method: 'POST', body: JSON.stringify({ allow: true }) })
  }, { method: CHATGPT_PLAN })
  assert.equal((await relay.promise).done.ok, true)
  assert.ok(allowed && beats.length > 1)
  const { connections } = await api.connections()
  assert.deepEqual(connections.map(({ id, kind, account_label: label }) => [id, kind, label]), [[account.id, 'chatgpt', 'Personal']])
  assert.ok((await api.appAccountModels('codex', account.id)).length > 0)
  await api.updateAppAccount('codex', account.id, { disconnect: true })
  assert.deepEqual((await api.connections()).connections, [])
})

test('added accounts sign in on every kind of App, and a chat, App switch and rule can name one', async t => {
  const { api } = await fixture(t, { ...MODELS, scenario: 'default' })
  const support = async () => Object.fromEntries((await api.capabilities()).harnesses.map((row) => [row.id, accountSupport(row)]))
  const kinds = Object.fromEntries(Object.entries(await support()).map(([id, row]) => [id, row.signIn]))
  assert.deepEqual(kinds, { claude: 'paste', codex: 'codex', grok: 'own_page', pi: 'paste', opencode: 'paste', agy: 'paste', muse: 'paste' })
  assert.match((await support()).agy.caution, /usual Antigravity account/)

  const account = await createNamedAppAccount(api, 'claude', 'Team')
  let sent = false
  const relay = relayAppAccountSignIn(api, 'claude', account.id, (view) => {
    if (sent || view.done) return
    sent = true
    void relay.input('SAMPLE-CODE')
  })
  assert.equal((await relay.promise).done.ok, true)
  assert.deepEqual((await api.appAccounts('claude')).accounts, [{ id: account.id, label: 'Team', status: 'ready' }])
  assert.equal((await api.appAccounts('grok')).accounts.length, 0, 'every App keeps its own list')
  await assert.rejects(createNamedAppAccount(api, 'claude', 'team'), (error) => error.status === 409)

  const other = await createNamedAppAccount(api, 'opencode', 'Team')
  const started = await api.startAppAccountSignIn('opencode', other.id)
  assert.equal(started.pastes_address, true)
  await assert.rejects(api.feedAppAccountSignIn('opencode', other.id, started.run_id, 'SAMPLE-CODE'), /whole address/)
  await api.feedAppAccountSignIn('opencode', other.id, started.run_id, 'http://127.0.0.1:49152/auth/callback?code=made-up&state=mock')
  assert.equal((await api.appAccounts('opencode')).accounts[0].status, 'ready')
  const listing = Object.entries(await support()).filter(([, row]) => row.models).map(([id]) => id)
  assert.deepEqual(listing.sort(), ['codex', 'grok', 'muse', 'opencode', 'pi'])
  assert.ok((await api.appAccountModels('codex', 'work')).length > 0)
  for (const [app, id] of [['claude', account.id], ['codex', 'client']]) {
    await assert.rejects(api.appAccountModels(app, id), (error) => error.status === 409)
  }

  const chat = await api.createSession({ harness: 'codex', workspace: '/preview/rma' })
  const moved = await api.switchChatApp(chat.id, 'codex', 'claude', account.id)
  assert.deepEqual([moved.harness, moved.app_account_id], ['claude', account.id])
  const back = await api.switchChatApp(chat.id, 'claude', 'codex')
  assert.equal(back.app_account_id, undefined, 'the existing sign-in is no account')
  const next = await api.setNextApp(chat.id, { harness: 'claude', appAccountId: account.id })
  assert.equal(next.app_account_id, account.id)
  await assert.rejects(api.switchChatApp(chat.id, 'claude', 'opencode', 'not-there'), (error) => error.status === 409)

  const rule = await api.saveRule({ name: 'Daily', trigger: { kind: 'webhook' }, harness: 'claude', app_account_id: account.id, workspace: '/preview/rma', machine: 'here', task: 'Go' })
  assert.equal(rule.app_account_id, account.id)
})

test('an App that signs in with a key takes one for an account and never gives it back', async t => {
  const { api } = await fixture(t, MODELS)
  const rows = Object.fromEntries((await api.capabilities()).harnesses.map((row) => [row.id, accountSupport(row)]))
  assert.equal(rows.kilo.key.extra.required, false)
  assert.deepEqual([rows.freehand.supported, rows.freehand.reason], [false, 'Update Freehand to add accounts.'])
  await assert.rejects(api.appAccounts('freehand'), (error) => error.status === 409)
  const account = await createNamedAppAccount(api, 'kilo', 'Client')
  await assert.rejects(api.startAppAccountSignIn('kilo', account.id), (error) => error.status === 409)
  await assert.rejects(api.saveAppAccountKey('kilo', account.id, { key: ' ' }), (error) => error.status === 400)
  const saved = await api.saveAppAccountKey('kilo', account.id, { key: 'made-up-key', extra: 'made-up-team' })
  assert.equal(saved.result.status, 'ready')
  assert.ok(!JSON.stringify([saved, await api.appAccounts('kilo')]).includes('made-up'))
})

test('ChatGPT sharing can be shown turned off', async t => {
  const { api, origin } = await fixture(t, MODELS)
  await fetch(`${origin}/__preview/reset`, { method: 'POST', body: JSON.stringify({ scenario: 'models', chatgpt_sharing: false }) })
  const { connections: [plan], chatgpt_sharing: sharing } = await api.connections()
  assert.equal(sharing.on, false)
  assert.deepEqual([plan.apps.codex.state, plan.apps.opencode.state], ['ready', 'unsupported'])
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
  assert.equal((await api.cloud()).account_sign_in_ended, true)
  await assert.rejects(api.call('GET', '/cloud/teams'), error => error.status === 401 && error.code === 'signed_out')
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

test('the automations scenario has a run that waits, and answering it frees its rule', async t => {
  const { api } = await fixture(t, { scenario: 'automations' })
  const rule = async (id) => (await api.automations()).find((row) => row.id === id)
  const chatOf = async (id) => (await api.sessions()).find((row) => row.id === id)

  const tests = await rule('rule-tests')
  const [run] = tests.runs
  assert.equal(run.status, 'running')
  const chat = await chatOf(run.chat)
  assert.equal(chat.status, 'waiting')
  assert.equal(chat.started_by, 'automation')
  assert.equal(chat.rule_id, tests.id)
  assert.ok(chat.title.startsWith(`${tests.name} - `))
  await assert.rejects(api.runRule(tests.id), (error) => error.status === 409)

  const [decision] = await api.decisions(run.chat)
  await api.answer(decision.id, 'allow')
  assert.equal((await rule('rule-tests')).runs[0].status, 'completed')

  const started = await api.runRule(tests.id)
  assert.equal(started.rule_id, tests.id)
  const saved = await api.saveRule({ ...tests, name: 'Tests', trigger: { kind: 'schedule', cron: '0 9 * * 1' } })
  assert.equal(saved.trigger.cron, '0 9 * * 1')
  assert.equal(saved.runs[0].chat, started.id, 'an edit keeps the runs')
  await api.setRuleEnabled(tests.id, false)
  assert.equal((await rule('rule-tests')).enabled, false)
  await api.removeRule(tests.id)
  assert.equal(await rule('rule-tests'), undefined)
})

test('the issues scenario answers per project folder, through the page’s own client', async t => {
  const { api } = await fixture(t, { scenario: 'issues' })
  const client = createGithubClient({ api })
  const seen = {}
  for (const { id, folders: [cwd] } of (await api.projects()).filter(({ id }) => id !== 'slow')) {
    const { status, items } = await client.listIssues({ cwd })
    seen[id] = status === 'ready' ? items.length : status
  }
  assert.deepEqual(seen, {
    rma: 3, quiet: 0, 'not-github': 'not-github', 'signed-out': 'signed-out', 'no-gh': 'not-installed', unreachable: 'error',
  })
  const cwd = '/preview/rma'
  assert.equal((await client.listIssues({ cwd, state: 'all' })).items.length, 4)
  assert.equal((await client.getPrChecks(144, { cwd })).items.filter((check) => check.status === 'failing').length, 1)
  assert.deepEqual((await client.getPrChecks(143, { cwd })).items, [])
  assert.match(await client.getChecksPrompt({ number: 144, title: 'Hold the list' }, { cwd }), /PR #144: Hold the list/)
})

test('a chat runs, stops, fails and finishes tasks, and loses them with its App', async t => {
  const { api, origin } = await fixture(t)
  const chat = await api.createSession({ harness: 'claude', workspace: '/preview/rma' })
  const steer = (body) => fetch(`${origin}/__preview/tasks`, { method: 'POST', body: JSON.stringify({ chat: chat.id, ...body }) })
  const read = async () => (await api.call('GET', `/sessions/${chat.id}/tasks?output=true`)).tasks
  assert.deepEqual(await read(), [])
  await api.prompt(chat.id, 'demo tasks 2')
  assert.deepEqual((await read()).map((task) => [task.state, task.can_stop]), [['running', true], ['running', true]])
  await steer({ run: 1, stoppable: false })
  const [first, , last] = await read()
  assert.ok(first.output)
  await assert.rejects(api.call('POST', `/sessions/${chat.id}/tasks/${last.id}/stop`, {}))
  await api.call('POST', `/sessions/${chat.id}/tasks/${first.id}/stop`, {})
  await steer({ fail: 1 })
  assert.deepEqual((await read()).map((task) => task.state), ['failed', 'running'])
  await steer({ finish: 1 })
  assert.deepEqual((await read()).map((task) => task.state), ['failed'])
  await api.stop(chat.id)
  assert.deepEqual(await read(), [])
})

test('the bots scenario has chats of bots, a run on request and a log RMA made', async t => {
  const { api, origin } = await fixture(t, { scenario: 'bots' })
  const chats = await api.sessions()
  assert.ok(chats.some(chat => chat.bot_id) && chats.some(chat => !chat.bot_id))
  const { bots } = await api.call('GET', '/bots?include=full')
  assert.ok(bots.some(({ config }) => config.id === 'morning-repo-digest'))
  const { rows } = await api.call('GET', '/native-chats')
  assert.deepEqual(rows.map(row => Boolean(row.managed)), [true, false])
  const run = await fetch(`${origin}/__preview/routine`, { method: 'POST', body: JSON.stringify({ bot: 'morning-repo-digest' }) })
  assert.equal(run.status, 200)
  const made = (await api.sessions()).filter(chat => !chats.some(({ id }) => id === chat.id))
  assert.deepEqual(made.map(({ bot_id, started_by }) => [bot_id, started_by]), [['morning-repo-digest', 'routine']])
})

test('the bot-events scenario has event routines in every state', async t => {
  const { api } = await fixture(t, { scenario: 'bot-events' })
  const { rows } = await api.call('GET', '/routines')
  const events = rows.filter(row => row.event)
  assert.ok(events.some(row => row.watch?.problem) && events.some(row => row.watch?.held) && events.some(row => !row.enabled))
  assert.ok(rows.some(row => row.kind === 'goal'))
  const known = await api.call('GET', '/event-routines')
  assert.equal(known.events.find(each => each.kind === 'check_failed').needs, 'gh_signed_out')
  const event = { kind: 'chat_finished', only_tells: true }
  const { routine } = await api.call('POST', '/event-routines', { bot_id: 'scout', name: 'N', instruction: 'I', event, replaces: 'goal-old' })
  const after = (await api.call('GET', '/routines')).rows
  assert.deepEqual(after.find(row => row.id === routine.id).event, event)
  assert.ok(!after.some(row => row.id === 'goal-old'))
})

test('the first-bot scenario starts with no bots', async t => {
  const { api } = await fixture(t, { scenario: 'first-bot' })
  const { bots } = await api.call('GET', '/bots?include=full')
  assert.deepEqual(bots, [])
})

test('the outside scenario continues a chat once, refuses one that is open elsewhere and copies it', async t => {
  const { api, origin } = await fixture(t, { scenario: 'outside' })
  const { rows } = await api.nativeChats()
  const named = (part) => rows.find(({ title }) => title.includes(part)).id
  const go = (id, body = {}) => api.call('POST', `/native-chats/${id}/continue`, body)
  const idle = named('legend')
  const first = await go(idle)
  assert.equal((await go(idle)).id, first.id)
  assert.equal(first.permission_mode, (await api.call('GET', `/native-chats/${idle}/settings`)).permission_mode)
  assert.equal((await go(idle, { permission_mode: 'plan', picked: ['permission_mode'] })).permission_mode, 'plan')
  assert.equal((await api.nativeChats()).rows.find(({ id }) => id === idle).managed, true)
  const busy = named('release script')
  await assert.rejects(go(busy), /open in VS Code/)
  assert.notEqual((await go(busy, { copy: true })).id, first.id)
  await fetch(`${origin}/__preview/outside`, { method: 'POST', body: '{"open":false}' })
  assert.ok((await go(busy)).id)
  const newest = await api.nativeChatHistory(named('importer'))
  const older = await api.nativeChatHistory(named('importer'), { before: newest.before })
  assert.equal(older.events.at(-1).seq + 1, newest.events[0].seq)
})

test('chats of other Apps are searched without opening them, and a continued one no longer', async t => {
  const { api, origin } = await fixture(t, { scenario: 'outside' })
  const { messages, left_out: leftOut } = await api.searchNativeChats('part 7 of')
  assert.equal(leftOut, 1, 'the conflicting copies')
  assert.equal(messages[0].app, 'claude')
  const [, record] = messages[0].message_id.split('-')
  const page = await api.nativeChatHistory(messages[0].chat_id, { from: record })
  assert.ok(page.events.some(({ message }) => message?.id === messages[0].message_id))
  assert.equal(page.next, String(page.events.at(-1).seq))
  const legend = async () => (await api.searchNativeChats('chart legend')).messages
  const [{ chat_id: id }] = await legend()
  await api.call('POST', `/native-chats/${id}/continue`, {})
  assert.deepEqual(await legend(), [])
  assert.ok((await api.searchMessages('chart legend')).messages.length)
  await fetch(`${origin}/__preview/search`, { method: 'POST', body: '{"fail":"outside"}' })
  await assert.rejects(api.searchNativeChats('chart legend'))
  assert.ok((await api.searchMessages('chart legend')).messages.length)
})

test('the search scenario answers a typed search over chats never opened, in parts and with a failure', async t => {
  const { api, origin } = await fixture(t, { scenario: 'search' })
  const set = (how) => fetch(`${origin}/__preview/search`, { method: 'POST', body: JSON.stringify(how) })
  const found = async (typed) => (await api.searchMessages(typed)).messages.map(({ session_id }) => session_id)
  assert.deepEqual([...new Set(await found('lighthouse'))].sort(), ['search-archived', 'search-ferry'])
  assert.deepEqual([...new Set(await found('کتاب'))], ['search-persian'])
  assert.ok((await api.searchMessages('MapLibre')).messages.some(({ bot_id }) => bot_id === 'scout'))
  await set({ step: 1 })
  assert.equal((await api.searchMessages('lighthouse')).complete, false)
  await set({ fail: true })
  await assert.rejects(api.searchMessages('lighthouse'))
})

test('the media scenario answers for every card, file and page its chat names', async t => {
  const { api, origin } = await fixture(t, { scenario: 'media' })
  const get = (path) => fetch(`${origin}${path}`, { headers: { Authorization: 'Bearer mock-preview' } })
  const [chat] = await api.sessions()
  assert.equal(await (await api.sessionFile(chat.id, 'docs/report.md')).text().then((text) => text.startsWith('# Report')), true)
  await assert.rejects(api.sessionFile(chat.id, 'docs/none.md'), (err) => err.status === 404)
  assert.equal((await api.linkPreview('https://example.com/tides', chat.id)).title, 'How tides work')
  assert.equal((await api.linkPicture('https://example.com/chart.png')).type, 'image/png')
  assert.equal((await get('/artifacts/media-page')).status, 200)
})

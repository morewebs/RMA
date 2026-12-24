import assert from 'node:assert/strict'
import test from 'node:test'
import {
  appRows,
  appStateWords,
  claudeIsBestEffort,
  connectionDetail,
  connectionFailure,
  connectionSummary,
  failureCopy,
  modelFacts,
  modelGroups,
  needsChatGptDisclosure,
  planAccountName,
  readChoiceId,
  hitPlanLimit,
  modelsToCome,
  sourceRepair,
  startChoices,
  unfinishedPlanAccount,
  voiceChoices,
  voiceOnly,
  worksInLabel,
} from './connections.js'

const server = (extra = {}) => ({
  id: 's1',
  kind: 'server',
  name: 'My server',
  base_url: 'http://localhost:4000/v1/',
  enabled: true,
  models: [
    { id: 'qwen-coder', name: 'qwen-coder', type: 'chat', tested: true, tools: true, context: 131072 },
    { id: 'whisper-1', name: 'whisper-1', type: 'speech_to_text', tested: false },
  ],
  apps: {
    opencode: { enabled: true, state: 'ready' },
    claude: { enabled: true, state: 'translated' },
    codex: { enabled: false, state: 'ready' },
  },
  ...extra,
})
const chatgpt = (apps) => ({
  id: 'c1', kind: 'chatgpt', name: 'ChatGPT', account_label: 'you@example.com', enabled: true, models: [], apps,
})

test('an App state is one plain sentence, with the daemon reason when it has one', () => {
  assert.equal(appStateWords({ state: 'ready' }), 'Ready')
  assert.equal(appStateWords({ state: 'translated' }), 'Ready, RMA translates')
  assert.equal(appStateWords({ state: 'untested' }), 'Not tested yet')
  assert.equal(appStateWords({ state: 'failed', reason: 'No tools' }), 'No tools')
  assert.equal(appStateWords({ state: 'unsupported' }), 'Not supported yet')
  assert.equal(appStateWords(undefined), 'Not tested yet')
})

test('Apps keep one order, and one that is not installed is left out', () => {
  assert.deepEqual(appRows(server()).map((row) => row.id), ['claude', 'codex', 'opencode'])
  const apps = [{ id: 'claude', installed: true }, { id: 'opencode', installed: false }]
  assert.deepEqual(appRows(server(), { apps }).map((row) => row.id), ['claude', 'codex'])
})

test('only an App that is on and works is counted', () => {
  assert.equal(worksInLabel(appRows(server())), 'Works in 2 Apps')
  assert.equal(worksInLabel(appRows(server({ apps: { claude: { enabled: true, state: 'ready' } } }))), 'Works in 1 App')
  assert.equal(worksInLabel(appRows(server({ apps: { claude: { enabled: true, state: 'failed' } } }))), 'Not on in any App')
})

test('a closed row says how much works, or that something is wrong', () => {
  assert.equal(connectionSummary(server()).text, '2 models, 2 Apps')
  assert.equal(connectionSummary(server({ enabled: false })).text, 'Off')
  assert.deepEqual(connectionSummary(server({ last_check: { ok: false, failed_step: 'reach' } })), { text: 'Needs attention', tone: 'warn' })
  assert.equal(connectionSummary(chatgpt({ codex: { enabled: true, state: 'ready' } })).text, 'Works in 1 App')
  assert.equal(connectionSummary(server({ models: [{ id: 'whisper-1', type: 'speech_to_text' }] })).text, '1 voice model')
})

test('an App that waits for a test is counted apart', () => {
  const waits = { enabled: true, state: 'untested' }
  assert.equal(connectionSummary(server({ apps: { claude: waits } })).text, '2 models, 1 App not tested yet')
  assert.equal(connectionSummary(server({ apps: { claude: waits, pi: { enabled: true, state: 'ready' } } })).text, '2 models, 1 App, 1 not tested yet')
})

test('a connection without models says whether they are coming', () => {
  const plan = chatgpt({ codex: { enabled: true, state: 'ready' } })
  assert.equal(modelsToCome(plan), 'finding')
  assert.equal(modelsToCome({ ...plan, last_check: { ok: false, failed_step: 'key' } }), null)
  assert.equal(modelsToCome(server({ models: [] })), 'untested')
  assert.equal(modelsToCome(server({ models: [], last_check: { ok: true } })), null)
  assert.equal(modelsToCome(server()), null)
  assert.equal(connectionSummary(server({ models: [] })).text, 'Not tested yet')
})

test('a chat offers what puts its source right', () => {
  const failed = (step) => server({ apps: { claude: { enabled: true, state: 'failed' } }, last_check: { ok: false, failed_step: step } })
  assert.equal(sourceRepair(failed('reach'), 'claude'), 'retry')
  assert.equal(sourceRepair(failed('key'), 'claude'), 'key')
  assert.equal(sourceRepair(failed('tools'), 'claude'), null)
  assert.equal(sourceRepair({ ...failed('reach'), enabled: false }, 'claude'), null)
  assert.equal(sourceRepair(server(), 'claude'), null)
  assert.equal(sourceRepair(null, 'claude'), null)
})

test('a plan that ran out is recognised in the last turn only', () => {
  const plan = chatgpt({})
  const said = { turnEnd: 'failed', text: "Failed: You've reached your ChatGPT plan limit." }
  assert.equal(hitPlanLimit(plan, [said]), true)
  assert.equal(hitPlanLimit(plan, [said, { kind: 'message', text: 'hello' }]), false)
  assert.equal(hitPlanLimit(server(), [said]), false)
  assert.equal(hitPlanLimit(plan, []), false)
})

test('an address is shown without its scheme or a credential', () => {
  assert.equal(connectionDetail(server()), 'localhost:4000/v1')
  assert.doesNotMatch(connectionDetail(server({ base_url: 'https://me:secret@box/v1' })), /secret/)
  assert.equal(connectionDetail(chatgpt({})), 'you@example.com')
})

test('each failure names the server and offers one action', () => {
  assert.deepEqual(
    ['reach', 'key', 'models', 'reply', 'tools', undefined].map((step) => failureCopy({ step, name: 'My server' }).action),
    ['retry', 'key', 'retry', 'model', 'model', 'retry'],
  )
  assert.equal(failureCopy({ step: 'reach', name: 'My server' }).title, "My server isn't answering.")
  assert.equal(failureCopy({ step: 'key', name: 'My server' }).title, 'My server refused the key.')
  assert.equal(failureCopy({ step: 'tools' }).title, "This model can chat but can't edit files.")
  assert.equal(failureCopy({ step: 'key', kind: 'chatgpt' }).action, 'signin')
  assert.equal(connectionFailure(server()), null)
  assert.equal(connectionFailure(server({ last_check: { ok: true } })), null)
})

test('ChatGPT asks once, before the first App other than Codex', () => {
  const codexOnly = chatgpt({ codex: { enabled: true }, opencode: { enabled: false }, pi: { enabled: false } })
  assert.equal(needsChatGptDisclosure(codexOnly, 'opencode', true), true)
  assert.equal(needsChatGptDisclosure(codexOnly, 'opencode', false), false)
  assert.equal(needsChatGptDisclosure(codexOnly, 'codex', true), false)
  const shared = chatgpt({ codex: { enabled: true }, opencode: { enabled: true }, pi: { enabled: false } })
  assert.equal(needsChatGptDisclosure(shared, 'pi', true), false)
  assert.equal(needsChatGptDisclosure(server(), 'claude', true), false)
})

test('with sharing off, Codex stays and the others say where to sign in', () => {
  const rows = appRows(chatgpt({
    codex: { enabled: true, state: 'ready' },
    opencode: { enabled: true, state: 'ready' },
    claude: { enabled: true, state: 'ready' },
  }), { chatgptSharing: { on: false } })
  const by = Object.fromEntries(rows.map((row) => [row.id, row]))
  assert.equal(by.codex.enabled, true)
  assert.equal(by.opencode.enabled, false)
  assert.equal(by.opencode.canTurnOn, false)
  assert.equal(by.opencode.text, 'Sign in to ChatGPT inside OpenCode')
  assert.equal(by.claude.text, 'Not available with ChatGPT right now')
  assert.equal(worksInLabel(rows), 'Works in 1 App')
})

test('models are grouped by type and searched by name', () => {
  assert.deepEqual(modelGroups(server().models).map((group) => group.id), ['chat', 'speech_to_text'])
  assert.deepEqual(modelGroups(server().models, 'WHISP').map((group) => group.id), ['speech_to_text'])
  assert.deepEqual(modelGroups(null), [])
})

test('an unknown context size is said, never guessed', () => {
  assert.equal(modelFacts({ id: 'a', type: 'chat', tested: true, context: 131072 }), 'Tested · 131K context')
  assert.equal(modelFacts({ id: 'a', type: 'chat', context: 1000000, images: true }), 'Not tested yet · 1M context · Images')
  assert.match(modelFacts({ id: 'a', type: 'chat' }), /Context size unknown/)
})

test('Claude Code is best effort only when it would run another maker', () => {
  assert.equal(claudeIsBestEffort(server()), true)
  assert.equal(claudeIsBestEffort(server({ models: [{ id: 'claude-opus', type: 'chat' }] })), false)
  // Said before the switch is on, so turning it on adds no line.
  assert.equal(claudeIsBestEffort(server({ apps: { claude: { enabled: false } } })), true)
  assert.equal(claudeIsBestEffort(server({ apps: { claude: { state: 'unsupported' } } })), false)
})

test('a voice choice that stopped working stays on screen and says so', () => {
  const choice = { connection_id: 's1', model: 'whisper-1' }
  const good = voiceChoices([server()], 'speech_to_text', choice)
  assert.equal(good.selected.name, 'whisper-1')
  assert.equal(good.selected.disabled, false)
  assert.deepEqual(readChoiceId(good.selected.id), choice)
  assert.match(voiceChoices([server({ enabled: false })], 'speech_to_text', choice).selected.detail, /Off/)
  const gone = voiceChoices([], 'speech_to_text', choice)
  assert.equal(gone.selected.detail, 'Its connection was removed')
  assert.equal(gone.rows.length, 1)
  assert.equal(voiceChoices([server()], 'text_to_speech').rows.length, 0)
})

test('the machine words are added only when they say more than the title', () => {
  assert.doesNotMatch(failureCopy({ step: 'reach', message: "The server isn't answering." }).detail, /The server/)
  assert.equal(failureCopy({ step: 'reach', message: 'Connection refused on port 4000' }).detail, 'Connection refused on port 4000')
})

test('a cancelled ChatGPT sign-in is picked up again instead of adding an account', () => {
  const accounts = [
    { id: 'a', label: 'Work', status: 'disconnected' },
    { id: 'b', label: 'ChatGPT', status: 'ready' },
    { id: 'c', label: 'ChatGPT 2', status: 'disconnected' },
  ]
  assert.equal(unfinishedPlanAccount(accounts, []).id, 'c')
  assert.equal(unfinishedPlanAccount(accounts, [{ id: 'c' }]), null)
  assert.equal(planAccountName(accounts), 'ChatGPT 3')
  assert.equal(planAccountName([]), 'ChatGPT')
})

test('new chats can start on a server that works, never on a ChatGPT plan', () => {
  const plan = chatgpt({ claude: { enabled: true, state: 'ready' } })
  const choices = startChoices([plan, server()], 'claude', 'Claude Code')
  assert.deepEqual(choices.rows.map((row) => row.id), ['app', 's1'])
  assert.equal(choices.selected.id, 'app')
  // Off for Codex, so it is not offered there.
  assert.deepEqual(startChoices([server()], 'codex', 'Codex').rows.map((row) => row.id), ['app'])
  // One that only waits for a test can be chosen, and says so.
  const waiting = startChoices([server({ apps: { claude: { enabled: true, state: 'untested' } } })], 'claude', 'Claude Code')
  assert.equal(waiting.rows[1].detail, 'Not tested yet')
  // A default that broke stays visible, so it can be changed.
  const broken = server({ enabled: false, apps: { claude: { enabled: true, state: 'failed', is_default: true } } })
  assert.equal(startChoices([broken], 'claude', 'Claude Code').selected.id, 's1')
})

test('a server with only voice models is told apart from one with none', () => {
  const voice = { id: 'whisper-1', type: 'speech_to_text' }
  assert.equal(voiceOnly({ models: [voice] }), true)
  assert.equal(voiceOnly({ models: [voice, { id: 'm' }] }), false)
  assert.equal(voiceOnly({ models: [] }), false)
})

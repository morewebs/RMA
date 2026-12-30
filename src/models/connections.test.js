import assert from 'node:assert/strict'
import test from 'node:test'
import {
  ACTION_WORDS,
  actionWords,
  appRows,
  appStateWords,
  claudeIsBestEffort,
  connectionDetail,
  connectionFailure,
  connectionStatus,
  connectionTrouble,
  failureCopy,
  localServersLeft,
  modelFacts,
  modelGroups,
  modelTestResult,
  needsChatGptDisclosure,
  openingModel,
  planAccountName,
  readChoiceId,
  serverRows,
  hitPlanLimit,
  modelsToCome,
  sourceRepair,
  startingApp,
  unfinishedPlanAccount,
  usableApps,
  voiceChoices,
  voiceOnly,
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
  assert.equal(appStateWords({ state: 'translated' }), 'Ready')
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

test('a list says the state of each in a few words', () => {
  const status = (extra) => connectionStatus(server(extra)).text
  assert.equal(status({}), '2 models')
  assert.equal(status({ models: [{ id: 'm' }] }), '1 model')
  assert.equal(status({ enabled: false }), 'Off')
  assert.equal(status({ last_check: { ok: false, failed_step: 'reach' } }), 'Not answering')
  assert.equal(status({ last_check: { ok: false, failed_step: 'key' } }), 'Key refused')
  assert.equal(status({ last_check: { ok: false, failed_step: 'tools' } }), 'Needs attention')
  assert.equal(connectionStatus(server({ last_check: { ok: false, failed_step: 'reach' } })).tone, 'warn')
  assert.equal(status({ models: [] }), 'Not tested')
  assert.equal(status({ apps: { claude: { enabled: false, state: 'ready' } } }), 'Off in every App')
  // Voice models serve plugins, so having no App is not worth a word.
  assert.equal(status({ models: [{ id: 'w', type: 'speech_to_text' }], apps: {} }), '1 voice model')
  const plan = chatgpt({ codex: { enabled: true, state: 'ready' } })
  assert.equal(connectionStatus(plan).text, 'Finding models…')
  assert.equal(connectionStatus({ ...plan, last_check: { ok: false, failed_step: 'key' } }).text, 'Sign in again')
})

test('a chat starts in an App that is made for the models', () => {
  assert.equal(startingApp(server()), 'opencode', 'Claude Code is not the first choice for another maker')
  assert.equal(startingApp(server({ models: [{ id: 'claude-opus', type: 'chat' }] })), 'claude')
  assert.equal(startingApp(server({ apps: { claude: { enabled: true, state: 'ready' } } })), 'claude')
  assert.equal(startingApp(server({ enabled: false })), null)
})

test('the Apps a chat can start in are the ones that are on and work', () => {
  assert.deepEqual(usableApps(server()).map((app) => app.id), ['claude', 'opencode'])
  // One that only waits for a test can be tried.
  assert.deepEqual(usableApps(server({ apps: { pi: { enabled: true, state: 'untested' } } })).map((app) => app.id), ['pi'])
  assert.deepEqual(usableApps(server({ enabled: false })), [])
  assert.deepEqual(usableApps(server({ last_check: { ok: false, failed_step: 'reach' } })), [])
})

test('a row that cannot be used says why and offers one action', () => {
  const trouble = (extra) => {
    const found = connectionTrouble(server(extra))
    return found && [found.text, found.action]
  }
  assert.equal(trouble({}), null)
  assert.deepEqual(trouble({ enabled: false }), ['Turned off', 'enabled'])
  assert.deepEqual(trouble({ last_check: { ok: false, failed_step: 'reach' } }), ["My server isn't answering.", 'retry'])
  assert.deepEqual(trouble({ last_check: { ok: false, failed_step: 'key' } }), ['My server refused the key.', 'key'])
  assert.deepEqual(trouble({ models: [] }), ['Test it to see its models.', 'test'])
  assert.deepEqual(trouble({ apps: { claude: { enabled: false, state: 'ready' } } }), ['Not turned on in any App.', 'apps'])
  // Voice models serve plugins, so having no App is not a problem.
  assert.equal(trouble({ models: [{ id: 'whisper-1', type: 'speech_to_text' }], apps: {} }), null)
  assert.deepEqual(connectionTrouble(chatgpt({})).action, null, 'a plan is still finding its models')
  for (const action of ['enabled', 'retry', 'key', 'signin', 'test', 'apps']) assert.ok(ACTION_WORDS[action], action)
})

test('a chat started from a row opens on a model that was tested', () => {
  assert.equal(openingModel(server({ models: [{ id: 'v', type: 'speech_to_text' }, { id: 'a' }, { id: 'b', tested: true, tools: true }] })), 'b')
  assert.equal(openingModel(server({ models: [{ id: 'a' }, { id: 'b', tested: true, tools: false }] })), 'a')
  assert.equal(openingModel(server({ models: [] })), null)
})

test('a connection without models says whether they are coming', () => {
  const plan = chatgpt({ codex: { enabled: true, state: 'ready' } })
  assert.equal(modelsToCome(plan), 'finding')
  assert.equal(modelsToCome({ ...plan, last_check: { ok: false, failed_step: 'key' } }), null)
  assert.equal(modelsToCome(server({ models: [] })), 'untested')
  assert.equal(modelsToCome(server({ models: [], last_check: { ok: true } })), null)
  assert.equal(modelsToCome(server()), null)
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
  assert.deepEqual(rows.filter((row) => row.enabled && row.works).map((row) => row.id), ['codex'])
})

test('models are grouped by type and searched by name', () => {
  assert.deepEqual(modelGroups(server().models).map((group) => group.id), ['chat', 'speech_to_text'])
  assert.deepEqual(modelGroups(server().models, 'WHISP').map((group) => group.id), ['speech_to_text'])
  assert.deepEqual(modelGroups(null), [])
})

test('only what is known about a model is said', () => {
  assert.equal(modelFacts({ id: 'a', type: 'chat', tested: true, context: 131072 }), '131K context')
  assert.equal(modelFacts({ id: 'a', type: 'chat', context: 1000000, images: true }), '1M context · Images')
  assert.equal(modelFacts({ id: 'a', type: 'chat' }), '')
  assert.equal(modelFacts({ id: 'a', type: 'chat', tools: false }), 'Can chat but not edit files')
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

test('a server with only voice models is told apart from one with none', () => {
  const voice = { id: 'whisper-1', type: 'speech_to_text' }
  assert.equal(voiceOnly({ models: [voice] }), true)
  assert.equal(voiceOnly({ models: [voice, { id: 'm' }] }), false)
  assert.equal(voiceOnly({ models: [] }), false)
})

test('a server that was sent no key needs one, and has none to replace', () => {
  const copy = failureCopy({ step: 'key', name: 'Box', message: 'This server needs a key.', hasKey: false })
  assert.deepEqual(copy, { title: 'Box needs a key.', detail: null, action: 'key' })
  assert.equal(actionWords('key', { has_key: false }), 'Add a key')
  assert.equal(actionWords('key', { has_key: true }), 'Replace key')
  assert.equal(actionWords('retry', { has_key: false }), 'Try again')
})

test('the usual local servers are named until they are added', () => {
  assert.deepEqual(localServersLeft(null), ['Ollama', 'LM Studio'])
  assert.deepEqual(localServersLeft([{ base_url: 'http://127.0.0.1:11434/v1' }]), ['LM Studio'])
  assert.deepEqual(localServersLeft([{ base_url: 'http://localhost:1234/v1' }, { base_url: 'http://[::1]:11434' }]), [])
  assert.deepEqual(localServersLeft([{ base_url: 'http://box.lan:11434/v1' }]), ['Ollama', 'LM Studio'])
})

test('a model row says what its own test found', () => {
  assert.deepEqual(modelTestResult(null), { state: 'ok', text: 'Works', detail: null })
  assert.deepEqual(modelTestResult({ id: 'reply', message: 'It answered 500.' }), { state: 'failed', text: 'No reply', detail: 'It answered 500.' })
  assert.equal(modelTestResult({ id: 'tools' }).text, "Can't edit files")
  assert.equal(modelTestResult({ id: 'reach' }).text, 'Not answering')
})

test("an App's page lists the servers it can run on, and says which are off", () => {
  const server = (id, use, more) => ({ id, name: id, kind: 'custom', base_url: `http://${id}.local/v1`, enabled: true, models: [{ id: 'm' }], apps: { codex: use }, ...more })
  const on = { enabled: true, state: 'ready' }
  const rows = serverRows([
    server('main', { ...on, is_default: true }),
    server('off', { enabled: false, state: 'ready' }),
    server('cannot', { enabled: false, state: 'unsupported' }),
    { ...server('elsewhere', on), apps: { opencode: on } },
  ], { id: 'codex', name: 'Codex' })
  assert.deepEqual(rows.map((row) => row.id), ['main', 'off'])
  assert.match(rows[0].detail, /New chats start here$/)
  assert.deepEqual(rows[1].status, { text: 'Off in Codex', tone: 'quiet' })
  assert.deepEqual(serverRows(null, { id: 'codex', name: 'Codex' }), [])
})

import assert from 'node:assert/strict'
import test from 'node:test'
import { filterPickerItems, pickerRows, pickerSections } from '../picker-filter.js'
import { argItems, takeCommands } from '../composer-menus.js'
import {
  APP_SECTION, APP_SOURCE, CONNECT_ROW, YOUR_SECTION, chatStart, connectedModel, connectedModelName, connectionRowId, defaultConnection,
  loadCollapsed, modelChoices, modelFromWord, modelSections, openingSections, pickedModel, saveCollapsed,
  sourceProblem, startChange, startOffer, startRows, takesConnections, typedModel,
} from './model-sections.js'

const appModels = [{ id: 'opus', name: 'Opus 5.6' }, { id: 'sonnet', name: 'Sonnet 5.6' }]
const server = (over = {}) => ({
  id: 'c1',
  name: 'My server',
  enabled: true,
  models: [
    { id: 'qwen-coder', name: 'qwen-coder', type: 'chat', tools: true, tested: true },
    { id: 'llama', name: 'llama', type: 'chat', tested: false },
    { id: 'whisper-1', name: 'whisper-1', type: 'speech_to_text' },
    { id: 'tts-1', name: 'tts-1', type: 'text_to_speech' },
  ],
  apps: { claude: { enabled: true, is_default: false, state: 'ready' } },
  ...over,
})
const sections = (over = {}) => modelSections({
  app: 'claude', appName: 'Claude Code', appModels, connections: [server()], selected: { model: 'opus' }, ...over,
})
const yours = (result) => result.items.filter((item) => item.group === YOUR_SECTION && !item.action)

test('the App and the connected models are two sections, and voice models are in neither', () => {
  const result = sections()
  assert.deepEqual(result.groups.map((group) => group.label), ['Claude Code', 'Your models'])
  assert.deepEqual(yours(result).map((item) => item.model), ['qwen-coder', 'llama'])
  assert.deepEqual(yours(result).map((item) => item.detail), [null, null])
  assert.equal(result.items.at(-1).id, CONNECT_ROW)
  assert.equal(result.selectedId, 'opus')
})

test('a machine that cannot answer has the plain App list', () => {
  const result = sections({ connections: null })
  assert.equal(result.groups, null)
  assert.equal(result.items, appModels)
  assert.equal(takesConnections('agy', []), false)
  assert.equal(takesConnections('agy', [server({ apps: { agy: { enabled: true, state: 'ready' } } })]), true)
})

test('with nothing connected the second section is only the way to connect', () => {
  const result = sections({ connections: [] })
  assert.deepEqual(result.items.slice(2).map((item) => item.id), [CONNECT_ROW])
  const remote = sections({ connections: [], canConnect: false, emptyLine: 'Add models on Studio' })
  assert.equal(remote.items.at(-1).name, 'Add models on Studio')
  assert.equal(remote.items.at(-1).disabled, true)
  assert.ok(!remote.items.some((item) => item.action))
})

test('search reaches the rows of a collapsed section', () => {
  const { items, groups } = sections()
  const collapsed = { [YOUR_SECTION]: true }
  const closed = pickerSections(filterPickerItems(items, ''), groups, { collapsed })
  assert.deepEqual(closed.map((section) => section.open), [true, false])
  assert.deepEqual(pickerRows(closed).map((row) => row.section ?? row.id), [APP_SECTION, 'opus', 'sonnet', YOUR_SECTION])
  const found = pickerSections(filterPickerItems(items, 'qwen'), groups, { collapsed, searching: true })
  // Only the section with a match, open, and no header in the arrow keys' way.
  assert.deepEqual(found.map((section) => section.id), [YOUR_SECTION])
  assert.deepEqual(pickerRows(found, { searching: true }).map((row) => row.model), ['qwen-coder'])
})

test('the section with the current model starts open, whatever was saved', () => {
  const both = { [APP_SECTION]: true, [YOUR_SECTION]: true }
  assert.deepEqual(openingSections(both, null), { [APP_SECTION]: false, [YOUR_SECTION]: true })
  assert.deepEqual(openingSections(both, APP_SOURCE), { [APP_SECTION]: false, [YOUR_SECTION]: true })
  assert.deepEqual(openingSections(both, 'c1'), { [APP_SECTION]: true, [YOUR_SECTION]: false })
})

test('collapse is remembered per App, and a broken store opens everything', () => {
  const real = globalThis.localStorage
  const data = new Map()
  globalThis.localStorage = {
    getItem: (key) => data.get(key) ?? null,
    setItem: (key, value) => data.set(key, String(value)),
  }
  const open = { [APP_SECTION]: false, [YOUR_SECTION]: false }
  try {
    saveCollapsed('claude', { ...open, [YOUR_SECTION]: true })
    assert.equal(loadCollapsed('claude')[YOUR_SECTION], true)
    assert.deepEqual(loadCollapsed('codex'), open)
    saveCollapsed('codex', { ...open, [APP_SECTION]: true })
    assert.equal(loadCollapsed('claude')[YOUR_SECTION], true)
    for (const key of data.keys()) data.set(key, 'not json')
    assert.deepEqual(loadCollapsed('claude'), open)
  } finally {
    globalThis.localStorage = real
  }
})

test('a source that stopped working is one disabled row with its reason', () => {
  const failed = server({ apps: { claude: { enabled: true, state: 'failed', reason: "My server isn't answering." } } })
  const [row, ...rest] = yours(sections({ connections: [failed] }))
  assert.equal(rest.length, 0)
  assert.equal(row.name, 'My server')
  assert.equal(row.disabled, true)
  assert.equal(row.detail, "My server isn't answering.")
  // Its models still find it, so a search says why they are missing.
  assert.equal(filterPickerItems([row], 'qwen').length, 1)
  assert.equal(pickedModel([row], row.id), null)
})

test('a signed-out ChatGPT is a row that signs in again, never a model', () => {
  const plan = server({
    id: 'gpt', name: 'ChatGPT', kind: 'chatgpt', last_check: { ok: false, failed_step: 'key' },
    apps: { codex: { enabled: true, state: 'failed', reason: 'ChatGPT needs you to sign in again.' } },
  })
  const row = (over) => sections({ app: 'codex', appName: 'Codex', connections: [plan], ...over }).items.find((item) => item.source === 'gpt')
  const open = row({ canSignIn: true })
  assert.equal(open.signIn, true)
  assert.ok(!open.disabled)
  assert.equal(open.detail, 'ChatGPT needs you to sign in again.')
  assert.equal(pickedModel([open], open.id), null)
  assert.equal(row().disabled, true, 'where nobody can sign in it only says why')
  const away = { ...plan, last_check: { ok: false, failed_step: 'reach' } }
  assert.equal(row({ canSignIn: true, connections: [away] }).disabled, true)
})

test('a source off for this App is not listed, unless this chat is on it', () => {
  const cases = [
    [server({ enabled: false }), 'My server is turned off.'],
    [server({ apps: { claude: { enabled: false, state: 'ready' } } }), 'My server is turned off for Claude Code.'],
    [server({ apps: {} }), "My server doesn't work in Claude Code."],
  ]
  for (const [connection, why] of cases) {
    assert.deepEqual(yours(sections({ connections: [connection] })), [])
    const result = sections({ connections: [connection], selected: { model: 'qwen-coder', source: 'c1' } })
    const [row] = yours(result)
    assert.equal(row.id, result.selectedId)
    assert.equal(row.detail, why)
    assert.equal(row.disabled, true)
  }
})

test('ChatGPT turned off across Apps stops every App but Codex', () => {
  const plan = server({
    id: 'gpt', name: 'ChatGPT', kind: 'chatgpt',
    apps: { claude: { enabled: true, state: 'translated' }, codex: { enabled: true, state: 'ready' } },
  })
  const off = { on: false, reason: null }
  const [row] = yours(sections({ connections: [plan], sharing: off }))
  assert.equal(row.disabled, true)
  assert.equal(row.detail, "ChatGPT isn't available in Claude Code right now.")
  assert.equal(yours(sections({ connections: [plan], sharing: { on: true } })).length, 2)
  assert.equal(yours(sections({ app: 'codex', appName: 'Codex', connections: [plan], sharing: off })).length, 2)
  // A chat that exists can neither move to ChatGPT nor go on there.
  const [closed] = yours(sections({ app: 'codex', appName: 'Codex', connections: [plan], sharing: off, inChat: true }))
  assert.equal(closed.disabled, true)
  assert.match(closed.detail, /no tools right now/)
})

test('a chat on a removed source, or a model no longer listed, still shows what it is on', () => {
  const gone = sections({ connections: [], selected: { model: 'qwen-coder', source: 'c1' } })
  assert.equal(yours(gone)[0].id, gone.selectedId)
  assert.equal(yours(gone)[0].detail, 'This model source was removed.')
  const remote = sections({ connections: [], selected: { model: 'gpt', source: 'private' }, inChat: true, canConnect: false })
  assert.equal(yours(remote)[0].detail, 'Managed on the computer running this chat.')
  assert.equal(yours(remote)[0].disabled, true)
  assert.equal(sourceProblem({ app: 'claude', appName: 'Claude Code', connection: undefined }), 'This model source was removed.')
  const old = sections({ selected: { model: 'old-model', source: 'c1' } })
  assert.equal(yours(old)[0].id, old.selectedId)
  assert.ok(!yours(old)[0].disabled)
})

test('a pick sets model and source together, and an App model clears the source', () => {
  const { items } = sections({ selected: { model: 'qwen-coder', source: 'c1' } })
  assert.deepEqual(pickedModel(items, connectionRowId('c1', 'llama')), { model: 'llama', source: 'c1' })
  assert.deepEqual(pickedModel(items, 'opus'), { model: 'opus', source: APP_SOURCE })
  assert.equal(pickedModel(items, CONNECT_ROW), null)
  assert.equal(pickedModel(items, 'nothing'), null)
})

test('one model name on two sources stays two rows', () => {
  const { items } = sections({
    appModels: [{ id: 'qwen-coder', name: 'Qwen' }],
    connections: [server(), server({ id: 'c2', name: 'Other' })],
    selected: { model: 'qwen-coder', source: 'c2' },
  })
  const rows = items.filter((item) => item.model === 'qwen-coder')
  assert.equal(new Set(rows.map((item) => item.id)).size, 3)
})

test('the default connection starts a chat on its first chat model', () => {
  const claude = { enabled: true, is_default: true, state: 'ready' }
  const voiceFirst = server({ apps: { claude }, models: [{ id: 'w', type: 'speech_to_text' }, { id: 'm', type: 'chat' }] })
  assert.deepEqual(defaultConnection({ app: 'claude', connections: [voiceFirst] }), { source: 'c1', model: 'm' })
  assert.equal(defaultConnection({ app: 'codex', connections: [voiceFirst] }), null)
  // The machine starts there after a failed test too, so the screen says so.
  const failed = server({ apps: { claude: { ...claude, state: 'failed' } } })
  assert.deepEqual(defaultConnection({ app: 'claude', connections: [failed] }), { source: 'c1', model: 'qwen-coder' })
  const unlisted = server({ apps: { claude }, models: [] })
  assert.deepEqual(defaultConnection({ app: 'claude', connections: [unlisted] }), { source: 'c1', model: null })
  assert.equal(defaultConnection({ app: 'claude', connections: [server({ apps: { claude }, enabled: false })] }), null)
  assert.equal(defaultConnection({ app: 'claude', connections: null }), null)
})

test('the picker offers to start new chats on what is picked, and to undo it', () => {
  const offer = (source, connections, over = {}) => startOffer({ app: 'claude', appName: 'Claude Code', source, connections, ...over })
  const plain = [server()]
  const chosen = [server({ apps: { claude: { enabled: true, is_default: true, state: 'ready' } } })]
  assert.deepEqual(offer('c1', plain), { connection: 'c1', from: null, name: 'My server' })
  assert.equal(offer('c1', chosen), null, 'it is the default already')
  assert.deepEqual(offer(APP_SOURCE, chosen), { connection: null, from: 'c1', name: "Claude Code's own models" })
  assert.equal(offer(APP_SOURCE, plain), null)
  // Nothing was picked yet, so there is nothing to keep.
  assert.equal(offer(null, chosen), null)
  assert.equal(offer('c1', [server({ kind: 'chatgpt' })]), null, 'a plan is never spent unasked')
  assert.equal(offer('c1', [server({ enabled: false })]), null)
  assert.equal(offer('c1', null), null)
})

test('/model can name a connected model and gets back the same pick', () => {
  const { items } = sections()
  const [choice] = argItems('qwen', modelChoices(items))
  assert.equal(choice.insertion, '"My server/qwen-coder"')
  const { run, text } = takeCommands(`/model ${choice.insertion} fix it`)
  assert.equal(text, 'fix it')
  assert.deepEqual(modelFromWord(items, run[0].arg), { model: 'qwen-coder', source: 'c1' })
  assert.deepEqual(modelFromWord(items, 'opus'), { model: 'opus', source: APP_SOURCE })
  assert.equal(modelFromWord(items, 'opusplan'), null)
  // Two sources of one name are told apart by id instead of guessed at.
  const twins = sections({ connections: [server(), server({ id: 'c2' })] }).items
  assert.deepEqual(modelFromWord(twins, 'c2/llama'), { model: 'llama', source: 'c2' })
})

test('a new chat says where it starts whenever the machine can be told', () => {
  const connections = [server({ apps: { claude: { enabled: true, is_default: true, state: 'failed' } } })]
  const start = (over) => chatStart({ app: 'claude', source: null, connections, ...over })
  // Nobody picked, so the default and its own model, not the App's.
  assert.deepEqual(start(), { source: 'c1', model: 'qwen-coder' })
  assert.deepEqual(start({ source: APP_SOURCE }), { source: APP_SOURCE })
  assert.deepEqual(start({ connections: [] }), { source: APP_SOURCE })
  assert.deepEqual(start({ source: 'c1' }), { source: 'c1' })
  // The list could not be read: a pick still counts, and an older RMA has no word for it.
  assert.equal(start({ connections: null, source: APP_SOURCE }).source, APP_SOURCE)
  assert.equal(start({ connections: null }).source, undefined)
  assert.equal(start({ connections: null, source: APP_SOURCE, older: true }).source, undefined)
  assert.equal(start({ app: 'agy', connections: null, source: APP_SOURCE }).source, undefined)
})

test('a typed model never leaves its source by a slip', () => {
  const type = (word, over = {}) => {
    const connections = over.connections ?? [server()]
    const source = over.source ?? null
    const { items } = sections({ connections, selected: { model: 'x', source } })
    return typedModel({ items, connections, source, word, app: 'claude', appName: 'Claude Code' })
  }
  const here = { source: 'c1' }
  assert.deepEqual(type('llama', here), { model: 'llama', source: 'c1' })
  assert.deepEqual(type('lama', here), { model: 'lama', source: 'c1' })
  assert.deepEqual(type('opus', here), { model: 'opus', source: APP_SOURCE })
  assert.deepEqual(type('My server/llama'), { model: 'llama', source: 'c1' })
  assert.deepEqual(type('opusplan'), { model: 'opusplan', source: APP_SOURCE })
  assert.match(type('My server/nothing').problem, /doesn't list a chat model called nothing/)

  const failed = server({ apps: { claude: { enabled: true, state: 'failed', reason: "My server isn't answering." } } })
  const down = { connections: [failed] }
  assert.deepEqual(type('My server/qwen-coder', { ...down, ...here }), { model: 'qwen-coder', source: 'c1' })
  assert.deepEqual(type('my server/new', { ...down, ...here }), { model: 'new', source: 'c1' })
  assert.equal(type('My server/qwen-coder', down).problem, "My server isn't answering.")
  // A removed source keeps its chat too.
  assert.deepEqual(type('llama', { connections: [], source: 'gone' }), { model: 'llama', source: 'gone' })
})

test('a connected model is named as its server names it', () => {
  assert.equal(connectedModelName([server()], 'c1', 'qwen-coder'), 'qwen-coder')
  assert.equal(connectedModelName([], 'c1', 'gone'), 'gone')
  assert.equal(connectedModelName([server()], 'c1', null), null)
})

test('a connected model says its thinking levels, and one nobody listed says none', () => {
  const plan = server({ models: [{ id: 'astra', name: 'Astra', type: 'chat', reasoning_efforts: ['low', 'max'] }] })
  assert.deepEqual(connectedModel([plan], 'c1', 'astra').reasoning_efforts, ['low', 'max'])
  assert.equal(connectedModel([plan], 'c1', 'gone'), null)
  assert.equal(connectedModel(null, 'c1', 'astra'), null)
})

test('each App says what its new chats run on, and what else they could', () => {
  const box = (extra = {}) => ({
    id: 'box', kind: 'server', name: 'Box', enabled: true, models: [{ id: 'm', type: 'chat' }],
    apps: { claude: { enabled: true, state: 'ready' }, codex: { enabled: false, state: 'ready' }, pi: { state: 'unsupported' } }, ...extra,
  })
  const plan = { id: 'plan', kind: 'chatgpt', name: 'ChatGPT', enabled: true, models: [{ id: 'g' }], apps: { codex: { enabled: true, state: 'ready' } } }
  const apps = [
    { id: 'claude', name: 'Claude Code', installed: true }, { id: 'codex', name: 'Codex', installed: true },
    { id: 'pi', name: 'Pi Agent', installed: true }, { id: 'opencode', name: 'OpenCode', installed: false },
    { id: 'grok', name: 'Grok Build', installed: true },
  ]
  const rows = startRows({ apps, connections: [box(), plan] })
  assert.deepEqual(rows.map((row) => [row.app, row.value]), [['claude', 'Its own models'], ['codex', 'Its own models'], ['pi', 'Its own models']])
  const codex = rows[1]
  // Off for Codex only: choosing it there turns it on. A plan is never a default.
  assert.deepEqual(codex.choices.map((entry) => [entry.id, Boolean(entry.disabled)]), [['app', false], ['box', false], ['plan', true]])
  assert.deepEqual(rows[2].choices.map((entry) => entry.id), ['app'])
  assert.deepEqual(startChange(codex, 'box'), { id: 'box', app: { enabled: true, is_default: true } })
  assert.equal(startChange(codex, 'app'), null)

  const failing = box({ apps: { claude: { enabled: true, state: 'failed', is_default: true } }, last_check: { ok: false, failed_step: 'reach' } })
  const [claude] = startRows({ apps, connections: [failing] })
  assert.equal(claude.value, 'Box')
  assert.match(claude.problem, /isn't answering/)
  assert.deepEqual(startChange(claude, 'app'), { id: 'box', app: { is_default: false } })
})

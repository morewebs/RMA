import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'

const store = new Map()
globalThis.localStorage = {
  getItem: (k) => (store.has(k) ? store.get(k) : null),
  setItem: (k, v) => store.set(k, String(v)),
  removeItem: (k) => store.delete(k),
  clear: () => store.clear(),
}

const {
  goneWords, loadStart, migrateStart, onStartChanged, rememberLast, resolveStart, startWithLast, startWithSame,
  startWithSetup, tellGone,
} = await import('./new-chat-start.js')
const { permissionAfter } = await import('./last-permission.js')
const { loadPresets, removePreset, storePresets } = await import('./presets.js')
const { loadDefaults, startRule } = await import('./defaults.js')

const MODES = ['plan', 'manual', 'accept_edits', 'auto', 'bypass_permissions'].map((w) => ({ w, l: w }))
const APPS = [
  { id: 'claude', permission_modes: MODES, default_permission: 'manual', fast_supported: false },
  { id: 'codex', permission_modes: MODES, default_permission: 'accept_edits', fast_supported: true },
]
const SETUP = { id: 'p-1', harness: 'codex', model: 'gpt', effort: 'high', permission: 'bypass_permissions', projectId: 'rma', fast: true }
const LAST = { harness: 'claude', model: 'opus', effort: 'low' }
const last = (over = {}) => ({ mode: 'last', setupId: null, fixed: null, last: { ...LAST, ...over }, told: null })
const same = (over = {}) => ({ ...last(), mode: 'same', ...over })
const models = (app, ...ids) => ({ app, rows: ids.map((model) => ({ model })) })

test('with nothing stored a new chat simply remembers', () => {
  localStorage.clear()
  assert.equal(loadStart().mode, 'last')
  assert.equal(resolveStart({ start: loadStart(), apps: APPS }).harness, null)
  rememberLast(LAST)
  const starts = resolveStart({ start: loadStart(), apps: APPS })
  assert.deepEqual([starts.harness, starts.model, starts.effort], ['claude', 'opus', 'low'])
})

test('a starred setup, or defaults that were really changed, stay in charge', () => {
  const star = migrateStart({ defaults: { harness: 'claude' }, setups: [{ ...SETUP, default: true }] })
  assert.equal(star.mode, 'same')
  assert.equal(star.setupId, 'p-1')
  const changed = migrateStart({
    defaults: { harness: 'codex', model: 'gpt', efforts: { codex: 'high', claude: 'low' }, permissions: { codex: 'plan' } },
    setups: [{ ...SETUP, default: false }],
  })
  assert.equal(changed.mode, 'same')
  assert.equal(changed.setupId, null)
  assert.deepEqual(changed.fixed, { harness: 'codex', model: 'gpt', effort: 'high', permission: 'plan' })
  const oneWord = migrateStart({ defaults: { model: 'opus', efforts: { claude: 'high' } } })
  assert.deepEqual(oneWord.fixed, { harness: 'claude', model: null, effort: 'high', permission: null })
})

test('everyone else gets what they used last', () => {
  for (const defaults of [null, {}, 'junk', { harness: null, efforts: [], permissions: {} }, { model: 'opus' }, { permissions: { claude: 'plan' } }]) {
    assert.equal(migrateStart({ defaults }).mode, 'last', JSON.stringify(defaults))
  }
})

test('damaged storage starts plain, and a value that is not a word is dropped', () => {
  const read = (old) => {
    localStorage.clear()
    localStorage.setItem('openremote-defaults', old)
    return loadStart()
  }
  assert.equal(read('nope{').mode, 'last')
  assert.equal(read(JSON.stringify({ efforts: { claude: 3, 'x y': null } })).mode, 'last')
  const fixed = read(JSON.stringify({ harness: 'claude', efforts: { claude: 'high', bad: 3 }, permissions: { claude: 3 } })).fixed
  assert.deepEqual(fixed, { harness: 'claude', model: null, effort: 'high', permission: null })
  localStorage.setItem('openremote-new-chat-start', 'nope{')
  localStorage.removeItem('openremote-defaults')
  assert.deepEqual(loadStart(), { mode: 'last', setupId: null, fixed: null, last: null, told: null })
})

test('starting a chat changes only what was used last', () => {
  localStorage.clear()
  startWithSame({ harness: 'codex', model: 'gpt', effort: 'high', permission: 'plan' })
  rememberLast(LAST)
  const start = loadStart()
  assert.deepEqual([start.mode, start.fixed.model, start.fixed.effort, start.fixed.permission], ['same', 'gpt', 'high', 'plan'])
  assert.deepEqual(start.last, { ...LAST, permission: null })
})

test('the move happens once, and before the old star is written away', () => {
  localStorage.clear()
  localStorage.setItem('openremote-presets', JSON.stringify([{ ...SETUP, name: 'Review', default: true }]))
  storePresets([...loadPresets(), { id: 'p-2', harness: 'claude' }])
  assert.equal(loadStart().setupId, 'p-1')
  startWithLast()
  assert.equal(loadStart().mode, 'last')
})

test('the star and Settings are one value', () => {
  localStorage.clear()
  storePresets([SETUP, { id: 'p-2', harness: 'claude' }])
  const heard = []
  const stop = onStartChanged((start, { reopen }) => heard.push([start.mode, start.setupId, reopen]))
  startWithSetup('p-2')
  startWithSame({ harness: 'claude' }, { reopen: true })
  startWithSetup('p-1')
  startWithLast()
  stop()
  assert.deepEqual(heard, [['same', 'p-2', false], ['same', null, true], ['same', 'p-1', false], ['last', null, false]])
  assert.equal(loadStart().fixed.harness, 'claude', 'the own choice waits for the next time')
  startWithSetup('p-1')
  storePresets(removePreset(loadPresets(), 'p-1'))
  assert.equal(loadStart().mode, 'last', 'a deleted setup takes its star with it')
})

test('always the same brings every value, the permission too', () => {
  const starts = resolveStart({ start: same({ setupId: 'p-1' }), setups: [SETUP], apps: APPS, models: models('codex', 'gpt') })
  assert.deepEqual(starts, {
    harness: 'codex', model: 'gpt', source: null, effort: 'high', permission: 'bypass_permissions', fast: true, projectId: 'rma', gone: null,
  })
  const fixed = { harness: 'claude', model: null, effort: null, permission: 'bypass_permissions' }
  assert.equal(resolveStart({ start: same({ fixed }), apps: APPS }).permission, 'bypass_permissions')
})

test('what was used last comes with the permission chosen last, full access included', () => {
  const chose = (word) => permissionAfter(null, { app: 'codex', word, modes: MODES })
  const permission = (word) => resolveStart({ start: last({ permission: 'manual' }), apps: APPS, permissions: chose(word) }).permission
  assert.equal(permission('plan'), 'plan')
  assert.equal(permission('bypass_permissions'), 'bypass_permissions')
  assert.equal(resolveStart({ start: last(), apps: APPS }).permission, null, 'none chosen: the App\'s own default')
  assert.equal(resolveStart({ start: last(), permissions: chose('plan') }).permission, null, 'not before the App is known')
  assert.equal(resolveStart({
    start: same({ fixed: { harness: 'claude', permission: 'plan' } }), apps: APPS, permissions: chose('bypass_permissions'),
  }).permission, 'plan', 'a combination keeps its own')
})

test('a chosen setup, App or model that is gone gives way to what was used last', () => {
  const check = (starts, gone) => {
    assert.deepEqual(starts.gone, gone)
    assert.deepEqual([starts.harness, starts.model, starts.permission], ['claude', 'opus', null], 'not the permission of what is gone')
  }
  check(resolveStart({ start: same({ setupId: 'p-9' }), setups: [SETUP], apps: APPS }), { what: 'setup' })
  check(resolveStart({ start: same({ fixed: { harness: 'grok', permission: 'bypass_permissions' } }), apps: APPS }), { what: 'app', harness: 'grok' })
  const start = same({ setupId: 'p-1' })
  const model = resolveStart({ start, setups: [SETUP], apps: APPS, models: models('codex', 'other') })
  check(model, { what: 'model', harness: 'codex', model: 'gpt' })
  assert.equal(model.projectId, 'rma', 'its project is still there')
  check(resolveStart({ start, setups: [SETUP], apps: APPS, models: models('claude', 'opus'), gone: model.gone }), model.gone)
  const nothing = resolveStart({ start: { ...start, last: null }, setups: [SETUP], apps: [APPS[0]] })
  assert.equal(nothing.harness, null)
  assert.equal(nothing.gone.what, 'app')
})

test('nothing is called gone before its list has answered', () => {
  const start = same({ setupId: 'p-1' })
  assert.equal(resolveStart({ start, setups: [SETUP] }).gone, null)
  assert.equal(resolveStart({ start, setups: [SETUP], apps: APPS, models: models('claude', 'opus') }).gone, null)
  assert.equal(resolveStart({ start, setups: [SETUP], apps: APPS, models: models('codex') }).gone, null, 'an empty list says nothing')
})

test('a model of the person\'s own server lasts as long as the server', () => {
  const start = last({ source: 'box', model: 'qwen' })
  assert.equal(resolveStart({ start, apps: APPS, models: models('claude', 'opus'), sources: ['box'] }).model, 'qwen')
  const without = resolveStart({ start, apps: APPS, sources: [] })
  assert.deepEqual([without.harness, without.model, without.source, without.effort], ['claude', null, null, null])
})

test('what is gone is said once, until something else is chosen', () => {
  localStorage.clear()
  startWithSame({ harness: 'grok' })
  const gone = { what: 'app', harness: 'grok' }
  assert.equal(tellGone(gone), true)
  assert.equal(tellGone(gone), false)
  assert.equal(loadStart().mode, 'same', 'the App can come back')
  startWithSame({ harness: 'grok' })
  assert.equal(tellGone(gone), true)
  startWithSetup('p-9')
  assert.equal(tellGone({ what: 'setup' }), true)
  assert.equal(loadStart().mode, 'last')
  assert.equal(goneWords(gone, { last: LAST }), 'Grok Build is not on this computer, so new chats start with what you used last.')
  assert.match(goneWords(gone, { where: 'Server' }), /^Grok Build is not on Server, .* the App's own defaults\.$/)
  assert.match(goneWords({ what: 'model', harness: 'codex', model: 'gpt' }, { last: LAST }), /^Codex no longer has /)
})

test('a new bot reads the same rule, without the permission', () => {
  localStorage.clear()
  storePresets([SETUP])
  startWithSetup('p-1')
  assert.deepEqual(loadDefaults(), { harness: 'codex', model: 'gpt', efforts: { codex: 'high' } })
  startWithLast()
  assert.deepEqual(loadDefaults(), { harness: null, model: null, efforts: {} })
})

test('a new automation starts on what New chat would', () => {
  const memory = permissionAfter(null, { app: 'codex', word: 'plan', modes: MODES })
  const starred = { start: same({ setupId: 'p-1' }), setups: [SETUP], permissions: memory }
  const pick = ({ harness, model, effort, permission }) => [harness, model, effort, permission]
  assert.deepEqual(pick(startRule(null, starred, APPS)), ['codex', 'gpt', 'high', 'bypass_permissions'], 'not the first App')
  assert.deepEqual(pick(startRule({}, { ...starred, start: last() }, APPS)), ['claude', 'opus', 'low', 'plan'])
  assert.deepEqual(pick(startRule({ harness: 'claude' }, starred, APPS)), ['claude', null, null, 'plan'], 'a draft keeps its App')
  assert.deepEqual(pick(startRule({ harness: 'codex', fromChat: true }, starred, APPS)), ['codex', null, null, 'plan'], 'and a chat its model')
  assert.equal(startRule(null, { ...starred, start: last({ harness: 'gone' }) }, APPS).harness, 'claude')
  assert.equal(startRule(null, { ...starred, start: last({ source: 'server' }) }, APPS).model, null)
  assert.equal(startRule(null, { ...starred, start: last() }, APPS, models('claude', 'sonnet')).model, null, 'its App no longer has it')
})

test('every place that starts a chat asks the one rule and reports what was used', () => {
  const read = (file) => readFileSync(new URL(file, import.meta.url), 'utf8')
  const page = read('./NewChat.jsx')
  assert.match(page, /start: resolveStart\(\{ \.\.\.newChats/)
  assert.match(page, /if \(used\) rememberLast\(used\)/)
  assert.match(page, /if \(id === starred\) startWithLast\(\)\s*else startWithSetup\(id\)/)
  assert.match(read('./features/island/newchat.js'), /resolveStart\(/)
  assert.match(read('./features/island/views/NewChat.jsx'), /onCreated: rememberLast/)
  assert.match(read('./settings-pages/Startup.jsx'), /<NewChatsStart menus=\{menus\} \/>/)
})

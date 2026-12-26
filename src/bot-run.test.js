import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'

const store = new Map()
globalThis.localStorage = { getItem: (k) => store.get(k) ?? null, setItem: (k, v) => store.set(k, String(v)) }

const {
  appChoices, appTrouble, botPermission, changesRun, chatPermission, chatRun, openingRun, pickAccount, pickApp, pickModel,
} = await import('./bot-run.js')
const { BOT_PERMISSIONS, rememberPermission } = await import('./last-permission.js')

const modes = (...words) => words.map((w) => ({ w, l: w }))
const CLAUDE = { id: 'claude', available: true, permission_modes: modes('manual', 'accept_edits', 'plan', 'auto', 'bypass_permissions') }
const CODEX = { id: 'codex', available: true, permission_modes: modes('manual', 'accept_edits', 'bypass_permissions') }
const GONE = { id: 'opencode', available: false }
const MODELS = [{ model: 'sonnet', resolved_model: 'claude-sonnet-9', reasoning_efforts: ['low', 'high'] }, { model: 'haiku' }]

test('a new bot starts on the App, model and effort the person uses', () => {
  const run = openingRun([CLAUDE, CODEX], { harness: 'codex', model: 'gpt', efforts: { codex: 'high' } })
  assert.equal(run.harness_id, 'codex')
  assert.equal(run.model, 'gpt')
  assert.equal(run.effort, 'high')
})

test('a default App that is not there gives way to one that is, without its model', () => {
  const run = openingRun([GONE, CLAUDE], { harness: 'opencode', model: 'x' })
  assert.equal(run.harness_id, 'claude')
  assert.equal(run.model, null)
  assert.equal(openingRun([GONE], { harness: 'opencode' }).harness_id, 'opencode', 'with none it names the default')
  assert.equal(openingRun([]).harness_id, null)
})

test('a new bot starts with the last permission the person picked, full access included', () => {
  store.clear()
  assert.equal(openingRun([CLAUDE]).permission_mode, 'ask_for_approval', 'nothing picked yet')
  rememberPermission('claude', 'bypass_permissions', CLAUDE.permission_modes)
  assert.equal(openingRun([CLAUDE]).permission_mode, 'full_access')
  rememberPermission(BOT_PERMISSIONS.id, 'read_only', BOT_PERMISSIONS.permission_modes)
  assert.equal(openingRun([CLAUDE]).permission_mode, 'read_only', 'one picked for a bot counts too')
  store.clear()
})

test('a permission keeps its meaning between a bot and an App, and never grows', () => {
  assert.equal(botPermission(CLAUDE, 'accept_edits'), 'workspace_write')
  assert.equal(botPermission(CLAUDE, 'auto'), 'ask_for_approval', 'a bot has no Auto')
  assert.equal(botPermission(CLAUDE, 'nonsense'), null, 'a word the App does not offer changes nothing')
  assert.equal(chatPermission('full_access', CODEX), 'bypass_permissions')
  assert.equal(chatPermission('workspace_write', CLAUDE), 'accept_edits')
  assert.equal(chatPermission('read_only', CODEX), 'manual', 'the strictest it has')
  assert.equal(chatPermission('full_access', { id: 'pi', permission_modes: [] }), null)
})

test('a pick clears what no longer fits it', () => {
  assert.deepEqual(pickApp('codex'), { harness_id: 'codex', app_account_id: null, model: null, default_model_connection_id: null, effort: null })
  assert.equal(pickAccount(undefined).app_account_id, null)
  assert.equal(pickModel({ model: 'sonnet' }, { effort: 'high', models: MODELS }).effort, 'high')
  assert.equal(pickModel({ model: 'haiku' }, { effort: 'high', models: MODELS }).effort, null)
  assert.equal(pickModel({ model: 'm', source: 'server-1' }).app_account_id, null, 'a connected model runs on no account')
})

test('what a chat runs on is kept by the word it is picked by', () => {
  const run = chatRun({ app: 'claude', model: 'claude-sonnet-9', effort: 'high' }, MODELS)
  assert.equal(run.model, 'sonnet')
  assert.equal(run.effort, 'high')
  assert.equal(run.default_model_connection_id, 'app', 'so a default source does not take it over')
  assert.equal(chatRun({ app: 'claude' }).default_model_connection_id, null)
})

test('only a real change is saved', () => {
  const config = { harness_id: 'claude', model: null, permission_mode: 'read_only' }
  assert.equal(changesRun(config, { harness_id: 'claude', model: null }), false)
  assert.equal(changesRun(config, { model: 'haiku' }), true)
  assert.equal(changesRun(config, { permission_mode: 'full_access' }), true)
})

test('an App that cannot run the bot says so, with what puts it right', () => {
  assert.equal(appTrouble(CLAUDE, { name: 'Claude Code' }), null)
  assert.deepEqual(appTrouble(GONE, { name: 'OpenCode', where: 'Studio' }), { fix: 'install', text: 'OpenCode is not installed on Studio.', blocks: true })
  assert.equal(appTrouble({ ...CLAUDE, enabled: false }, { name: 'Claude Code' }).fix, 'apps')
  assert.equal(appTrouble({ ...CLAUDE, signed_in: false }, { name: 'Claude Code' }).blocks, false)
  assert.equal(appTrouble({ ...CLAUDE, signed_in: false }, { name: 'Claude Code', accountId: 'work' }), null)
  assert.equal(appTrouble(null).blocks, true)
  assert.deepEqual(appChoices([GONE, CLAUDE]).map(({ app, note }) => [app.id, note]), [['claude', null], ['opencode', 'Not installed']])
})

test('App, model and permission are never behind another control', () => {
  const read = (file) => readFileSync(new URL(file, import.meta.url), 'utf8')
  const create = read('./BotCreate.jsx')
  assert.match(create, /<BotRunPickers /)
  assert.doesNotMatch(create, /More options|<select/)
  const css = read('./bots-place.css')
  assert.doesNotMatch(css, /box-shadow/)
  assert.match(css, /prefers-reduced-motion: reduce/)
  assert.match(css, /html\[data-reduce-motion\]/)
})

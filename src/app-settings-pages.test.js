import assert from 'node:assert/strict'
import test from 'node:test'
import {
  APP_PAGES, chosen, modelWord, pageSummary, pageTitle, setChoice, setModelWord, setToggle, toggleOn,
} from './app-settings-pages.js'

const rowsOf = (appId) => [...APP_PAGES[appId].home, ...Object.values(APP_PAGES[appId].pages).flat()].flatMap((group) => group.rows)
const rowAt = (appId, path) => rowsOf(appId).find((row) => row.path?.join('.') === path)

test('every row is one setting, in one place, and every page can be reached', () => {
  for (const appId of Object.keys(APP_PAGES)) {
    const paths = rowsOf(appId).filter((row) => row.path).map((row) => row.path.join('.'))
    assert.equal(new Set(paths).size, paths.length, appId)
    const linked = APP_PAGES[appId].home.flatMap((group) => group.rows).filter((row) => row.kind === 'page').map((row) => row.id)
    for (const id of Object.keys(APP_PAGES[appId].pages)) assert.ok(linked.includes(id), `${appId}: ${id}`)
    for (const id of linked) assert.ok(pageTitle(appId, id))
  }
})

test('a switch that is on by default is off only when the file says so', () => {
  const row = rowAt('opencode', 'compaction.auto')
  assert.equal(toggleOn({}, row), true)
  assert.equal(toggleOn(setToggle({}, row, false), row), false)
  assert.equal(toggleOn({}, rowAt('opencode', 'compaction.background')), false)
})

test('turning Freehand compaction off keeps the settings that go with it', () => {
  const row = rowAt('freehand', 'compaction')
  assert.deepEqual(setToggle({ compaction: { model: 'small' } }, row, false), { compaction: { model: 'small', enabled: false } })
  assert.deepEqual(setToggle({}, row, false), { compaction: false })
})

test('a choice writes what the App reads, and one it does not know is shown as it is', () => {
  const row = rowAt('opencode', 'snapshot')
  assert.deepEqual(setChoice({}, row, 'false'), { snapshot: false })
  assert.deepEqual(chosen({ snapshot: false }, row), { id: 'false', known: true })
  assert.deepEqual(setChoice({ snapshot: false }, row, ''), {})
  assert.deepEqual(chosen({ snapshot: 'hourly' }, row), { id: 'hourly', known: false })
})

test('a default model is one word, also for an App that keeps its provider apart', () => {
  const pi = rowAt('pi', 'defaultModel')
  const set = setModelWord({}, pi, 'openrouter/anthropic/claude-sonnet-4')
  assert.deepEqual(set, { defaultProvider: 'openrouter', defaultModel: 'anthropic/claude-sonnet-4' })
  assert.equal(modelWord(set, pi), 'openrouter/anthropic/claude-sonnet-4')
  assert.deepEqual(setModelWord(set, pi, ''), {})
  const opencode = rowAt('opencode', 'model')
  assert.deepEqual(setModelWord({}, opencode, 'openai/gpt-6'), { model: 'openai/gpt-6' })
})

test('a row says what its page has set, older OpenCode providers included', () => {
  const says = (id, settings, view) => pageSummary('opencode', id, { settings, view })
  assert.equal(says('providers', {}), 'None added')
  assert.equal(says('providers', { provider: { a: {} }, providers: { b: {} } }), '2 added')
  assert.equal(says('tools', { permissions: { bash: 'ask' } }), '1 permission set')
  assert.equal(says('context', { compaction: { auto: false } }), 'Never compacted')
  assert.equal(says('file', {}, { primary_path: 'C:\\Users\\me\\opencode.json' }), 'opencode.json')
  assert.equal(says('keys', {}, { auth: { accounts: [{}], api_keys: [{}] } }), '2 saved')
})

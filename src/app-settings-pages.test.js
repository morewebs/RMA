import assert from 'node:assert/strict'
import test from 'node:test'
import {
  APP_PAGES, chosen, foldSummary, modelWord, setChoice, setModelWord, setToggle, settingRows, toggleOn,
} from './app-settings-pages.js'

const rowAt = (appId, path) => settingRows(appId).find((row) => row.path?.join('.') === path)
const pick = (settings, row) => chosen(settings, row).id

test('every row is one setting, in one place, with a name of its own', () => {
  for (const appId of Object.keys(APP_PAGES)) {
    const rows = settingRows(appId)
    const paths = rows.filter((row) => row.path).map((row) => row.path.join('.'))
    assert.equal(new Set(paths).size, paths.length, appId)
    // The search points at a row by its label.
    assert.equal(new Set(rows.map((row) => row.label)).size, rows.length, appId)
    assert.equal(APP_PAGES[appId].filter((group) => group.kind === 'providers').length, 1, appId)
    assert.equal(rows.filter((row) => row.kind === 'file').length, 1, appId)
  }
  assert.deepEqual(settingRows('claude'), [])
})

test('a switch that is on by default is off only when the file says so', () => {
  const row = rowAt('opencode', 'compaction.auto')
  assert.equal(toggleOn({}, row), true)
  assert.equal(toggleOn(setToggle({}, row, false), row), false)
  assert.equal(toggleOn({}, rowAt('opencode', 'compaction.background')), false)
})

test('web search is taken out of the file when it is on, since OpenCode skips `true`', () => {
  const row = rowAt('opencode', 'websearch')
  assert.deepEqual(setToggle({}, row, false), { websearch: false })
  assert.deepEqual(setToggle({ websearch: false }, row, true), {})
})

test('turning Freehand compaction off keeps the settings that go with it', () => {
  const row = rowAt('freehand', 'compaction')
  assert.deepEqual(setToggle({ compaction: { model: 'small' } }, row, false), { compaction: { model: 'small', enabled: false } })
  assert.deepEqual(setToggle({}, row, false), { compaction: false })
})

test('a choice writes what the App reads, and one it does not know is shown as it is', () => {
  const row = rowAt('opencode', 'autoupdate')
  assert.deepEqual(setChoice({}, row, 'disable'), { autoupdate: false })
  assert.equal(pick({ autoupdate: false }, row), 'disable')
  assert.equal(pick({ autoupdate: 'notify' }, row), 'notify')
  assert.deepEqual(setChoice({ autoupdate: false }, row, ''), {})
  const odd = chosen({ autoupdate: 'hourly' }, row)
  assert.equal(odd.id, 'hourly')
  assert.equal(odd.options.at(-1).label, 'hourly')
})

test('a setting the file has under its newer name is changed there', () => {
  const updates = rowAt('opencode', 'autoupdate')
  assert.equal(pick({ update: 'disable' }, updates), 'disable')
  assert.deepEqual(setChoice({ update: 'notify' }, updates, 'disable'), { update: 'disable' })
  assert.deepEqual(setToggle({ snapshots: true }, rowAt('opencode', 'snapshot'), false), { snapshots: false })
  const planning = rowAt('opencode', 'agent.plan.model')
  assert.deepEqual(setModelWord({}, planning, 'openai/a'), { agent: { plan: { model: 'openai/a' } } })
  assert.deepEqual(setModelWord({ agents: { plan: { mode: 'primary' } } }, planning, 'openai/a'), { agents: { plan: { mode: 'primary', model: 'openai/a' } } })
})

test('a chat can start in an agent of the person’s own, not in a helper', () => {
  const row = rowAt('opencode', 'default_agent')
  const settings = { agent: { reviewer: {}, plan: {}, title: {}, digger: { mode: 'subagent' } } }
  assert.deepEqual(chosen(settings, row).options.map(({ id }) => id), ['', 'build', 'plan', 'reviewer'])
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

test('a fold says how much in it is set, or what it is for', () => {
  const folds = APP_PAGES.opencode.flatMap((group) => group.rows ?? []).filter((row) => row.kind === 'fold')
  const says = (label, settings) => foldSummary(settings, folds.find((row) => row.label === label))
  assert.equal(says('Compaction', {}), 'Model, background and tokens')
  assert.equal(says('Compaction', { compaction: { background: true, buffer: 4096 } }), '2 set')
  assert.equal(says('Each tool', { permission: { bash: 'ask' } }), '1 set')
})

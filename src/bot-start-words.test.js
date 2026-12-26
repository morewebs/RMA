import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import { startMessage, startWords } from './bot-start-words.js'

const read = (name) => readFileSync(new URL(name, import.meta.url), 'utf8')
const MODELS = [
  { model: 'opus', reasoning_efforts: ['low', 'high'] },
  { model: 'haiku', reasoning_efforts: [] },
]
const run = { appId: 'claude', appName: 'Claude Code', models: MODELS, efforts: ['low', 'high'], modelName: 'Opus', connections: null, source: null }
const items = [{ id: 'opus', name: 'Opus' }, { id: 'haiku', name: 'Haiku' }]
const start = (text, config = {}, more = {}) => startMessage(text, { config, run, items, ...more })

test('the first message to a bot takes the words its pickers can follow, and no others', () => {
  assert.deepEqual(startWords().map(({ name }) => name), ['model', 'effort', 'permissions'])
  assert.deepEqual(startWords([{ name: 'models', action: 'model' }, { name: 'mcp', action: 'mcp' }]).at(-1).name, 'models')
})

test('a word changes the run and leaves the message', () => {
  assert.deepEqual(start('/effort high Sum up my week'), { text: 'Sum up my week', change: { effort: 'high' } })
  assert.deepEqual(start('Sum up my week'), { text: 'Sum up my week', change: null })
  assert.deepEqual(start('/permissions read_only'), { text: '', change: { permission_mode: 'read_only' } })
  const { change } = start('/model haiku go', { effort: 'high' })
  assert.equal(change.model, 'haiku')
  assert.equal(change.effort, null, 'an effort the new model has not got does not follow it')
  assert.deepEqual(start('/effort'), { text: '', change: null })
})

test('a word that names nothing here is refused before a chat is made', () => {
  assert.throws(() => start('/effort extreme go'), /Opus has no effort called extreme\./)
  assert.throws(() => start('/permissions always go'), /no permission called always/)
})

test('the box has the menu, the notice strip and the pickers of any other message box', () => {
  const box = read('./BotStart.jsx')
  assert.match(box, /<ComposerStart menus=\{menus\}/)
  assert.match(box, /if \(menus\.onKeyDown\(event\)\) return/)
  assert.match(box, /runs: picks \? START_WORDS : \[\]/)
  assert.match(box, /<ProblemNotice text=\{error\?\.text \?\? null\}/)
  assert.doesNotMatch(box, /cv-error-line/)
  assert.match(read('./BotsView.jsx'), /const runs = said \? \{ \.\.\.runCfg, \.\.\.said \} : runCfg/)
  assert.match(read('./useComposerMenus.jsx'), /own: ownCommands\(\{ inChat, cloud: cloudReady \}\)\.filter\(canRun\)/)
})

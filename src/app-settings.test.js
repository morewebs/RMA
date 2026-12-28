import assert from 'node:assert/strict'
import test from 'node:test'
import {
  REDACTED_SECRET,
  apiKeyStatus,
  buildSavePayload,
  carryChanges,
  isDraftDirty,
  isEnvVarRef,
  presetProviderConfig,
  providersMap,
  setIn,
  setProvidersMap,
  uniqueId,
  validateJsonDraft,
} from './app-settings.js'

test('secret and environment-variable references classify cleanly per App', () => {
  assert.equal(isEnvVarRef('pi', 'OPENAI_API_KEY'), true)
  assert.equal(isEnvVarRef('pi', 'sk-secret-value'), false)
  assert.equal(isEnvVarRef('opencode', '{env:OPENROUTER_API_KEY}'), true)
  assert.equal(isEnvVarRef('opencode', 'OPENROUTER_API_KEY'), false)
  assert.equal(isEnvVarRef('freehand', 'ANTHROPIC_API_KEY'), true)

  assert.equal(apiKeyStatus('pi', REDACTED_SECRET).kind, 'saved')
  assert.equal(apiKeyStatus('pi', 'OPENAI_API_KEY').kind, 'env')
  assert.equal(apiKeyStatus('opencode', '{env:OPENAI_API_KEY}').kind, 'env')
  assert.equal(apiKeyStatus('opencode', 'sk-new-secret').kind, 'unsaved')
  assert.equal(apiKeyStatus('pi', '').kind, 'none')
})

test('provider presets avoid ID collisions and preserve App schemas', () => {
  const existing = new Set(['ollama', 'ollama-2'])
  assert.equal(uniqueId(existing, 'ollama'), 'ollama-3')

  const piOllama = presetProviderConfig('pi', 'ollama', existing)
  assert.equal(piOllama.id, 'ollama-3')
  assert.equal(piOllama.config.api, 'openai-completions')
  assert.ok(Array.isArray(piOllama.config.models) && piOllama.config.models.length > 0)

  const ocRouter = presetProviderConfig('opencode', 'openrouter', new Set())
  assert.equal(ocRouter.id, 'openrouter')
  assert.equal(ocRouter.config.settings.apiKey, '{env:OPENROUTER_API_KEY}')
  assert.ok(ocRouter.config.models['anthropic/claude-sonnet-4'])

  const fhLm = presetProviderConfig('freehand', 'lmstudio', new Set())
  assert.equal(fhLm.id, 'lmstudio')
  assert.equal(fhLm.config.config.api_base, 'http://127.0.0.1:1234/v1')
  assert.equal(fhLm.config.config.auth, 'api_key')
})

test('providersMap, setProvidersMap, and setIn update cleanly without mutating inputs', () => {
  const originalSettings = { compaction: { enabled: true }, customFlag: 'keep-me' }
  const originalModels = { providers: { local: { baseUrl: 'http://localhost:11434/v1', models: [] } } }

  const nextSettings = setIn(originalSettings, ['compaction', 'reserveTokens'], 20000)
  assert.equal(originalSettings.compaction.reserveTokens, undefined)
  assert.equal(nextSettings.compaction.reserveTokens, 20000)
  assert.equal(nextSettings.customFlag, 'keep-me')

  const map = providersMap('pi', nextSettings, originalModels)
  assert.ok(map.local)

  const updated = setProvidersMap('pi', nextSettings, originalModels, {
    ...map,
    openrouter: presetProviderConfig('pi', 'openrouter', new Set(['local'])).config,
  })
  assert.ok(updated.modelsConfig.providers.openrouter)
  assert.equal(originalModels.providers.openrouter, undefined)
})

test('a setting that is taken out leaves nothing behind', () => {
  assert.deepEqual(setIn({ a: { b: { c: 1 } }, d: 2 }, ['a', 'b', 'c'], undefined), { d: 2 })
  assert.deepEqual(setIn({ a: { b: 1, c: 2 } }, ['a', 'b'], undefined), { a: { c: 2 } })
  assert.deepEqual(setIn({ a: {} }, ['a', 'b'], undefined), { a: {} })
})

test('a save keeps what was written to the file in the meantime', () => {
  const from = { model: 'a', share: 'auto', providers: { x: { name: 'X' }, y: {} } }
  const to = { share: 'auto', providers: { x: { name: 'New' } } }
  const onto = { model: 'a', share: 'manual', theme: 'dark', providers: { x: { name: 'X', url: 'u' }, y: {}, z: {} } }
  assert.deepEqual(carryChanges(from, to, onto), { share: 'manual', theme: 'dark', providers: { x: { name: 'New', url: 'u' }, z: {} } })
  assert.equal(carryChanges(from, structuredClone(from), onto), onto)
  assert.deepEqual(carryChanges({ list: [1] }, { list: [1, 2] }, { list: [3] }), { list: [1, 2] })
})

test('a save keeps the order of the keys, which decides between permission patterns', () => {
  const text = JSON.stringify
  const file = { theme: 'a', bash: { 'git *': 'allow', '*': 'ask', 'a *': 'deny' }, model: 'm' }
  // Another value stays in its place, and a new key goes to the end.
  assert.equal(text(carryChanges(file, setIn(setIn(file, ['theme'], 'b'), ['bash', 'ls'], 'allow'), file)),
    text({ theme: 'b', bash: { 'git *': 'allow', '*': 'ask', 'a *': 'deny', ls: 'allow' }, model: 'm' }))
  // The file's order counts, whatever order the change was made in.
  const sorted = { bash: { '*': 'ask', 'a *': 'deny', 'git *': 'allow' }, model: 'm', theme: 'a' }
  assert.equal(text(carryChanges(sorted, setIn(sorted, ['model'], 'n'), file)), text({ ...file, model: 'n' }))
  // What was put first, in between or in another order by hand stays there.
  const rules = { 'rm *': 'deny', 'git *': 'allow' }
  for (const typed of [{ '*': 'ask', ...rules }, { 'rm *': 'deny', '*': 'ask', 'git *': 'allow' }, { 'git *': 'allow', 'rm *': 'deny' }]) {
    assert.equal(text(carryChanges(rules, typed, rules)), text(typed))
  }
  // With a key that was written elsewhere in the meantime, too.
  assert.equal(text(carryChanges(rules, { '*': 'ask', ...rules }, { ...rules, ls: 'allow' })), text({ '*': 'ask', ...rules, ls: 'allow' }))
  assert.equal(text(carryChanges(rules, { 'git *': 'allow', 'rm *': 'deny' }, { ...rules, ls: 'allow' })), text({ 'git *': 'allow', 'rm *': 'deny', ls: 'allow' }))
})

test('JSON validator, dirty check, and save payload builder enforce contract', () => {
  assert.equal(validateJsonDraft('{ "a": 1 }').ok, true)
  assert.equal(validateJsonDraft('[1, 2]').ok, false)
  assert.equal(validateJsonDraft('{ bad json').ok, false)

  const initial = { settings: { compaction: { auto: true } }, models_config: null }
  assert.equal(isDraftDirty(initial, { settings: { compaction: { auto: true } }, models_config: null }), false)
  assert.equal(isDraftDirty(initial, { settings: { compaction: { auto: false } }, models_config: null }), true)

  const payload = buildSavePayload({
    appId: 'pi',
    settings: { defaultModel: 'gpt-5' },
    modelsConfig: { providers: {} },
    mode: 'replace',
    forceOverwriteInvalid: true,
  })
  assert.deepEqual(payload, {
    settings: { defaultModel: 'gpt-5' },
    models_config: { providers: {} },
    mode: 'replace',
    force_overwrite_invalid: true,
  })
})

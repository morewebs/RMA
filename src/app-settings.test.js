import assert from 'node:assert/strict'
import test from 'node:test'
import {
  REDACTED_SECRET,
  apiKeyStatus,
  buildSavePayload,
  isDraftDirty,
  isEnvVarRef,
  presetProviderConfig,
  providerPresets,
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

test('DeepSeek, Qwen and Moonshot are one press away for Pi and OpenCode only', () => {
  const vendors = {
    deepseek: ['https://api.deepseek.com/v1', 'deepseek-chat', 'DEEPSEEK_API_KEY'],
    qwen: ['https://dashscope.aliyuncs.com/compatible-mode/v1', 'qwen-max', 'DASHSCOPE_API_KEY'],
    moonshot: ['https://api.moonshot.cn/v1', 'moonshot-v1-32k', 'MOONSHOT_API_KEY'],
  }
  for (const [id, [url, model, env]] of Object.entries(vendors)) {
    const pi = presetProviderConfig('pi', id, new Set([id]))
    assert.equal(pi.id, `${id}-2`)
    assert.equal(pi.config.baseUrl, url)
    assert.equal(pi.config.models[0].id, model)
    assert.equal(apiKeyStatus('pi', pi.config.apiKey).kind, 'env')
    const open = presetProviderConfig('opencode', id, new Set())
    assert.equal(open.config.settings.baseURL, url)
    assert.equal(open.config.settings.apiKey, `{env:${env}}`)
    assert.ok(open.config.models[model])
    for (const app of ['pi', 'opencode']) assert.ok(providerPresets(app).some((preset) => preset.id === id))
    assert.ok(!providerPresets('freehand').some((preset) => preset.id === id))
  }
  assert.ok(providerPresets('freehand').some((preset) => preset.id === 'ollama'))
})

// Pure helpers for per-App native configuration (Pi Agent, OpenCode, Freehand).
// Keeps every native JSON structure intact, strips/preserves write-only secrets,
// and provides vendor presets for custom providers and local models.

export const REDACTED_SECRET = '__RMA_REDACTED__'

export const PI_APIS = [
  { id: 'openai-completions', label: 'OpenAI Chat Completions' },
  { id: 'openai-responses', label: 'OpenAI Responses' },
  { id: 'anthropic-messages', label: 'Anthropic Messages' },
  { id: 'google-generative-ai', label: 'Google Gemini' },
  { id: 'mistral-conversations', label: 'Mistral Conversations' },
  { id: 'bedrock-converse-stream', label: 'AWS Bedrock Converse' },
]

export const OPENCODE_PACKAGES = [
  { id: '@ai-sdk/openai-compatible', label: 'OpenAI Compatible (@ai-sdk/openai-compatible)' },
  { id: '@ai-sdk/openai', label: 'OpenAI (@ai-sdk/openai)' },
  { id: '@ai-sdk/anthropic', label: 'Anthropic (@ai-sdk/anthropic)' },
  { id: '@ai-sdk/google', label: 'Google Gemini (@ai-sdk/google)' },
  { id: '@openrouter/ai-sdk-provider', label: 'OpenRouter (@openrouter/ai-sdk-provider)' },
]

export function cloneJson(value) {
  return value == null ? null : structuredClone(value)
}

export function isSecretRedacted(value) {
  return value === REDACTED_SECRET
}

export function isEnvVarRef(appId, value) {
  if (typeof value !== 'string') return false
  const trimmed = value.trim()
  if (!trimmed) return false
  if (appId === 'pi') return /^[A-Z][A-Z0-9_]*$/.test(trimmed)
  if (appId === 'opencode') return /^\{env:[A-Za-z_][A-Za-z0-9_]*\}$/.test(trimmed)
  return /^[A-Z][A-Z0-9_]*$/.test(trimmed)
}

export function apiKeyStatus(appId, value) {
  if (value === REDACTED_SECRET) return { kind: 'saved', label: 'Key saved' }
  if (typeof value !== 'string' || !value.trim()) return { kind: 'none', label: 'No key' }
  if (isEnvVarRef(appId, value)) return { kind: 'env', label: 'Key from a variable' }
  return { kind: 'unsaved', label: 'New key' }
}

export function getIn(obj, path, fallback = undefined) {
  let cur = obj
  for (const key of path) {
    if (!cur || typeof cur !== 'object' || !(key in cur)) return fallback
    cur = cur[key]
  }
  return cur === undefined ? fallback : cur
}

const isMap = (value) => Boolean(value) && typeof value === 'object' && !Array.isArray(value)

/** The same settings with one changed. `undefined` takes it out, and what held only it. */
export function setIn(obj, path, value) {
  const root = isMap(obj) ? structuredClone(obj) : {}
  if (value === undefined) return withoutIn(root, path)
  let cur = root
  for (const key of path.slice(0, -1)) {
    if (!isMap(cur[key])) cur[key] = {}
    cur = cur[key]
  }
  cur[path.at(-1)] = value
  return root
}

function withoutIn(root, path) {
  const holders = [root]
  for (const key of path.slice(0, -1)) {
    const next = holders.at(-1)[key]
    if (!isMap(next)) return root
    holders.push(next)
  }
  if (!Object.hasOwn(holders.at(-1), path.at(-1))) return root
  for (let at = path.length - 1; at >= 0; at -= 1) {
    delete holders[at][path[at]]
    if (Object.keys(holders[at]).length) break
  }
  return root
}

const same = (a, b) => a === b || (JSON.stringify(a) ?? null) === (JSON.stringify(b) ?? null)

/** `keys`, with the `others` it lacks: each before the one it comes before there, or at the end. */
function withKeys(keys, others) {
  const all = [...keys]
  let next
  for (const key of [...others].reverse()) {
    if (!all.includes(key)) all.splice(next === undefined ? all.length : all.indexOf(next), 0, key)
    next = key
  }
  return all
}

/** The order the keys have in `onto`, or in `to` when they were put in another one there. */
function keyOrder(before, to, onto) {
  const [was, is, there] = [before, to, onto].map(Object.keys)
  const moved = !same(was.filter((key) => Object.hasOwn(to, key)), is.filter((key) => Object.hasOwn(before, key)))
  return moved ? withKeys(is, there) : withKeys(there, is)
}

/**
 * What changed between `from` and `to`, put on top of `onto`: a file that was
 * edited elsewhere in the meantime keeps those edits, and what was taken out
 * stays out. A list counts as one value. The order of the keys is kept too, as
 * it can have a meaning: OpenCode goes by the last permission pattern that fits.
 */
export function carryChanges(from, to, onto) {
  if (same(from, to)) return onto
  if (!isMap(to) || !isMap(onto)) return to
  const before = isMap(from) ? from : {}
  const next = { ...onto }
  for (const key of new Set([...Object.keys(before), ...Object.keys(to)])) {
    if (same(before[key], to[key])) continue
    if (!Object.hasOwn(to, key)) delete next[key]
    else next[key] = carryChanges(before[key], to[key], onto[key])
  }
  return Object.fromEntries(keyOrder(before, to, onto).filter((key) => Object.hasOwn(next, key)).map((key) => [key, next[key]]))
}

export function parseCsvWords(text) {
  return String(text ?? '')
    .split(',')
    .map((s) => s.trim())
    .filter(Boolean)
}

export function parseLineList(text) {
  return String(text ?? '')
    .split('\n')
    .map((s) => s.trim())
    .filter(Boolean)
}

export function formatLineList(arr) {
  return Array.isArray(arr) ? arr.join('\n') : ''
}

export function uniqueId(existingIds, base) {
  const clean = String(base || 'custom')
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9-_]+/g, '-')
    .replace(/^-+|-+$/g, '') || 'custom'
  if (!existingIds.has(clean)) return clean
  let i = 2
  while (existingIds.has(`${clean}-${i}`)) i += 1
  return `${clean}-${i}`
}

export function presetProviderConfig(appId, presetId, existingIds = new Set()) {
  if (appId === 'pi') {
    const table = {
      ollama: {
        id: uniqueId(existingIds, 'ollama'),
        config: {
          baseUrl: 'http://127.0.0.1:11434/v1',
          api: 'openai-completions',
          apiKey: 'ollama',
          models: [
            { id: 'qwen2.5-coder:14b', name: 'Qwen 2.5 Coder 14B', reasoning: false, input: ['text'], contextWindow: 32768, maxTokens: 8192 },
          ],
        },
      },
      lmstudio: {
        id: uniqueId(existingIds, 'lmstudio'),
        config: {
          baseUrl: 'http://127.0.0.1:1234/v1',
          api: 'openai-completions',
          apiKey: 'lm-studio',
          models: [
            { id: 'local-model', name: 'LM Studio Local Model', reasoning: false, input: ['text'], contextWindow: 32768, maxTokens: 8192 },
          ],
        },
      },
      openrouter: {
        id: uniqueId(existingIds, 'openrouter'),
        config: {
          baseUrl: 'https://openrouter.ai/api/v1',
          api: 'openai-completions',
          apiKey: 'OPENROUTER_API_KEY',
          models: [
            { id: 'anthropic/claude-sonnet-4', name: 'Claude Sonnet 4 (OpenRouter)', reasoning: true, input: ['text', 'image'], contextWindow: 200000, maxTokens: 16384 },
          ],
        },
      },
      'openai-compatible': {
        id: uniqueId(existingIds, 'custom-openai'),
        config: {
          baseUrl: 'https://api.example.com/v1',
          api: 'openai-completions',
          apiKey: 'OPENAI_API_KEY',
          models: [
            { id: 'gpt-4o-mini', name: 'Custom Model', reasoning: false, input: ['text'], contextWindow: 128000, maxTokens: 16384 },
          ],
        },
      },
      'anthropic-compatible': {
        id: uniqueId(existingIds, 'custom-anthropic'),
        config: {
          baseUrl: 'https://api.anthropic.com/v1',
          api: 'anthropic-messages',
          apiKey: 'ANTHROPIC_API_KEY',
          models: [
            { id: 'claude-sonnet-4-20250514', name: 'Claude Sonnet 4', reasoning: true, input: ['text', 'image'], contextWindow: 200000, maxTokens: 16384 },
          ],
        },
      },
    }
    return table[presetId] ?? table['openai-compatible']
  }

  if (appId === 'opencode') {
    const table = {
      ollama: {
        id: uniqueId(existingIds, 'ollama'),
        config: {
          name: 'Ollama',
          package: '@ai-sdk/openai-compatible',
          settings: { baseURL: 'http://127.0.0.1:11434/v1', apiKey: 'ollama' },
          models: {
            'qwen2.5-coder:14b': {
              name: 'Qwen 2.5 Coder 14B',
              limit: { context: 32768, output: 8192 },
              capabilities: { reasoning: false, attachment: false, toolcall: true },
            },
          },
        },
      },
      lmstudio: {
        id: uniqueId(existingIds, 'lmstudio'),
        config: {
          name: 'LM Studio',
          package: '@ai-sdk/openai-compatible',
          settings: { baseURL: 'http://127.0.0.1:1234/v1', apiKey: 'lm-studio' },
          models: {
            'local-model': {
              name: 'Local Model',
              limit: { context: 32768, output: 8192 },
              capabilities: { reasoning: false, attachment: false, toolcall: true },
            },
          },
        },
      },
      openrouter: {
        id: uniqueId(existingIds, 'openrouter'),
        config: {
          name: 'OpenRouter',
          package: '@openrouter/ai-sdk-provider',
          settings: { apiKey: '{env:OPENROUTER_API_KEY}' },
          models: {
            'anthropic/claude-sonnet-4': {
              name: 'Claude Sonnet 4',
              limit: { context: 200000, output: 16384 },
              capabilities: { reasoning: true, attachment: true, toolcall: true },
            },
          },
        },
      },
      'openai-compatible': {
        id: uniqueId(existingIds, 'custom-openai'),
        config: {
          name: 'OpenAI Compatible',
          package: '@ai-sdk/openai-compatible',
          settings: { baseURL: 'https://api.example.com/v1', apiKey: '{env:OPENAI_API_KEY}' },
          models: {
            'custom-model': {
              name: 'Custom Model',
              limit: { context: 128000, output: 16384 },
              capabilities: { reasoning: false, attachment: false, toolcall: true },
            },
          },
        },
      },
      'anthropic-compatible': {
        id: uniqueId(existingIds, 'custom-anthropic'),
        config: {
          name: 'Anthropic Compatible',
          package: '@ai-sdk/anthropic',
          settings: { baseURL: 'https://api.anthropic.com/v1', apiKey: '{env:ANTHROPIC_API_KEY}' },
          models: {
            'claude-sonnet-4-20250514': {
              name: 'Claude Sonnet 4',
              limit: { context: 200000, output: 16384 },
              capabilities: { reasoning: true, attachment: true, toolcall: true },
            },
          },
        },
      },
    }
    return table[presetId] ?? table['openai-compatible']
  }

  // Freehand named connection presets
  const table = {
    ollama: {
      id: uniqueId(existingIds, 'ollama'),
      config: {
        name: 'Ollama (Local)',
        config: {
          provider: 'openai',
          model: 'qwen2.5-coder:14b',
          api_base: 'http://127.0.0.1:11434/v1',
          api_key_env: 'OLLAMA_API_KEY',
          auth: 'api_key',
        },
      },
    },
    lmstudio: {
      id: uniqueId(existingIds, 'lmstudio'),
      config: {
        name: 'LM Studio (Local)',
        config: {
          provider: 'openai',
          model: 'local-model',
          api_base: 'http://127.0.0.1:1234/v1',
          api_key_env: 'LM_STUDIO_API_KEY',
          auth: 'api_key',
        },
      },
    },
    openrouter: {
      id: uniqueId(existingIds, 'openrouter'),
      config: {
        name: 'OpenRouter',
        config: {
          provider: 'openai',
          model: 'openai/gpt-4o',
          api_base: 'https://openrouter.ai/api/v1',
          api_key_env: 'OPENROUTER_API_KEY',
          auth: 'api_key',
        },
      },
    },
    'openai-compatible': {
      id: uniqueId(existingIds, 'openai'),
      config: {
        name: 'OpenAI API Key',
        config: {
          provider: 'openai',
          model: 'gpt-4o',
          api_base: 'https://api.openai.com/v1',
          api_key_env: 'OPENAI_API_KEY',
          auth: 'api_key',
        },
      },
    },
    'anthropic-compatible': {
      id: uniqueId(existingIds, 'anthropic'),
      config: {
        name: 'Anthropic Claude',
        config: {
          provider: 'anthropic',
          model: 'claude-sonnet-4-20250514',
          api_base: 'https://api.anthropic.com/v1',
          api_key_env: 'ANTHROPIC_API_KEY',
          auth: 'api_key',
        },
      },
    },
  }
  return table[presetId] ?? table['openai-compatible']
}

export function providersMap(appId, settings, modelsConfig) {
  if (appId === 'pi') {
    const raw = modelsConfig?.providers
    return raw && typeof raw === 'object' && !Array.isArray(raw) ? raw : {}
  }
  if (appId === 'opencode') {
    const raw = settings?.providers
    return raw && typeof raw === 'object' && !Array.isArray(raw) ? raw : {}
  }
  if (appId === 'freehand') {
    const raw = settings?.connections
    return raw && typeof raw === 'object' && !Array.isArray(raw) ? raw : {}
  }
  return {}
}

/** OpenCode's older `provider` section, which has a shape of its own. */
export function olderProviders(settings) {
  const raw = settings?.provider
  return raw && typeof raw === 'object' && !Array.isArray(raw) ? raw : {}
}

export function setProvidersMap(appId, settings, modelsConfig, nextMap) {
  if (appId === 'pi') {
    const nextModels = setIn(modelsConfig ?? {}, ['providers'], nextMap)
    return { settings, modelsConfig: nextModels }
  }
  if (appId === 'opencode') {
    return { settings: setIn(settings ?? {}, ['providers'], nextMap), modelsConfig }
  }
  if (appId === 'freehand') {
    return { settings: setIn(settings ?? {}, ['connections'], nextMap), modelsConfig }
  }
  return { settings, modelsConfig }
}

export function validateJsonDraft(text, label = 'Configuration JSON') {
  try {
    const parsed = JSON.parse(text)
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
      return { ok: false, value: null, error: `${label} must be a JSON object.` }
    }
    return { ok: true, value: parsed, error: null }
  } catch (err) {
    return { ok: false, value: null, error: `${label} is invalid JSON: ${err.message}` }
  }
}

export function isDraftDirty(initial, draft) {
  return JSON.stringify(initial?.settings ?? {}) !== JSON.stringify(draft?.settings ?? {}) ||
    JSON.stringify(initial?.models_config ?? null) !== JSON.stringify(draft?.models_config ?? null)
}

export function buildSavePayload({
  appId,
  settings,
  modelsConfig,
  mode = 'merge',
  forceOverwriteInvalid = false,
}) {
  return {
    settings: settings ?? {},
    ...(appId === 'pi' ? { models_config: modelsConfig ?? { providers: {} } } : {}),
    mode,
    ...(forceOverwriteInvalid ? { force_overwrite_invalid: true } : {}),
  }
}

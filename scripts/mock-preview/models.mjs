// Model connections, voice defaults and App sign-ins for the preview, all in
// memory. It answers the same shapes the daemon does and reaches no server:
// what a check finds is decided by words in the address (docs/mock-preview.md).

import { randomUUID } from 'node:crypto'

export const CHAT_APPS = [
  ['claude', 'Claude Code'], ['codex', 'Codex'], ['opencode', 'OpenCode'],
  ['kilo', 'Kilo Code'], ['pi', 'Pi Agent'], ['freehand', 'Freehand'],
]
const APP_NAME = new Map(CHAT_APPS)

// Added accounts, with one App for every way of signing in, and one whose
// installed version cannot have them.
const appAccounts = (sign_in, more = {}) => ({
  supported: true, caution: null, reason: null, sign_in, key: null, identity_checked: true, models: false, usage: false, ...more,
})
export const APP_ACCOUNTS = {
  claude: appAccounts('paste', { usage: true }),
  codex: appAccounts('codex', { models: true, usage: true }),
  grok: appAccounts('own_page', { models: true, usage: true }),
  pi: appAccounts('paste', { models: true }),
  opencode: appAccounts('paste', { models: true }),
  agy: appAccounts('paste', { identity_checked: false, caution: 'Signing in here may sign you out of your usual Antigravity account.' }),
  kilo: appAccounts('key', {
    identity_checked: false,
    key: { label: 'Kilo API key', help_url: 'https://kilo.example.test/keys', extra: { label: 'Organization ID', required: false } },
  }),
  muse: appAccounts('paste', { models: true, usage: true }),
  freehand: appAccounts('page', { supported: false, reason: 'Update Freehand to add accounts.' }),
}
// Apps whose page returns to a server on their own computer, and where to.
const WAITS_HERE = new Set(['pi', 'opencode'])
const ENDS_ON = 'http://127.0.0.1:49152/auth/callback'
// What an added account of these lists. Codex accounts list the plan's models.
const ACCOUNT_MODELS = {
  grok: [['grok-4.7', 'Grok 4.7']],
  pi: [['openai/gpt-6.1-sol', 'GPT-6.1 Sol']],
  opencode: [['openai/gpt-6.1-sol', 'GPT-6.1 Sol']],
  muse: [['muse-spark-preview', 'Muse Spark']],
}
// The one format each of these takes. The other Apps speak all of them.
const SPEAKS = { claude: 'messages', codex: 'responses' }
const TYPES = ['chat', 'speech_to_text', 'text_to_speech']
const VOICE = { speech_to_text: 'speech to text', text_to_speech: 'text to speech' }
const STEPS = ['reach', 'key', 'models', 'reply', 'tools']
const PICKABLE = ['ready', 'translated', 'untested']
const LIMIT = 'Not supported yet'

// The detail of a failed step, and what it means for an App.
const FAILURE = {
  reach: 'Nothing answered at this address within 10 seconds.',
  key: 'It answered 401 Unauthorized.',
  models: 'It answered with an empty list.',
  reply: 'The test message got no answer.',
  tools: 'The model answered in words instead of using the test tool.',
}
const failedReason = (step, name) => ({
  reach: `${name} isn't answering.`,
  key: `${name} refused the key.`,
  models: `${name} lists no models.`,
  reply: `${name} didn't reply to a test message.`,
}[step] ?? "This model can chat but can't edit files.")

/** A refusal with the status and words the daemon would answer. */
export class Refusal extends Error {
  constructor(status, message, extra = {}) {
    super(message)
    this.status = status
    this.body = { error: message, ...extra }
  }
}

const model = (id, name, extra = {}) => ({ id, name, type: 'chat', tested: false, ...extra })
const named = (list) => list.map(([id, name, extra]) => model(id, name, extra))

const PLAN_MODELS = named([
  ['gpt-5.5', 'GPT-5.5', { context: 400_000, tools: true, images: true, tested: true }],
  ['gpt-5.5-codex', 'GPT-5.5 Codex', { context: 400_000, tools: true, images: true }],
  ['gpt-5.5-mini', 'GPT-5.5 mini', { context: 400_000, tools: true, images: true }],
])
const SERVER_MODELS = named([
  ['qwen3-coder-30b', 'Qwen3 Coder 30B', { context: 262_144, tools: true, tested: true }],
  ['qwen3-32b', 'Qwen3 32B', { context: 131_072 }],
  ['deepseek-v3.2', 'DeepSeek V3.2', { context: 163_840 }],
  ['devstral-small', 'Devstral Small', { context: 131_072 }],
  ['glm-4.6', 'GLM 4.6', { context: 204_800 }],
  ['gpt-oss-120b', 'GPT-OSS 120B', { context: 131_072 }],
  ['gpt-oss-20b', 'GPT-OSS 20B', { context: 131_072 }],
  ['kimi-k2', 'Kimi K2'],
  ['llama-3.3-70b', 'Llama 3.3 70B', { context: 131_072 }],
  ['minimax-m2', 'MiniMax M2'],
  ['gemma-3-27b', 'Gemma 3 27B', { images: true }],
  ['mistral-small', 'Mistral Small'],
])
const OLLAMA_MODELS = named([
  ['qwen3-coder:30b', 'qwen3-coder:30b', { context: 262_144 }],
  ['gpt-oss:20b', 'gpt-oss:20b', { context: 131_072 }],
  ['llama3.2:3b', 'llama3.2:3b'],
])
const VOICE_MODELS = [
  model('whisper-1', 'whisper-1', { type: 'speech_to_text', tested: true }),
  model('whisper-large-v3', 'whisper-large-v3', { type: 'speech_to_text' }),
  model('kokoro', 'kokoro', { type: 'text_to_speech' }),
]
const OLLAMA = 'http://localhost:11434/v1'
// Sample models that fail a test of their own, on a server that works.
const MODEL_FAILS = { 'minimax-m2': 'tools', 'mistral-small': 'reply' }

/**
 * The address as a person types it, as RMA keeps it. The daemon owns the full
 * rules (openremote-core address.rs); this is enough for sample data.
 */
function cleanAddress(raw) {
  let text = String(raw ?? '').trim().replace(/^["']+|["']+$/g, '').trim()
  if (!text) throw new Refusal(400, 'Enter the address of the server.')
  if (!/^https?:\/*/i.test(text)) {
    const local = /^(localhost|127\.|10\.|192\.168\.|\[|[^/:]+\.local\b|[^/.:]+(:|\/|$))/i.test(text)
    text = `${local ? 'http' : 'https'}://${text}`
  }
  let url
  try { url = new URL(text.replace(/^(https?):\/*/i, '$1://')) } catch { throw new Refusal(400, "That doesn't look like a server address.") }
  if (url.username || url.password) throw new Refusal(400, 'Put the key in the key field, not in the address.')
  let path = url.pathname.replace(/\/{2,}/g, '/').replace(/\/+$/, '')
    .replace(/\/(chat\/completions|responses|messages|models|audio\/(transcriptions|speech))$/i, '')
    .replace(/(\/v1)+$/i, '/v1')
  if (!/\/v\d+$/i.test(path)) path += '/v1'
  return url.origin + path
}

const cleanKey = (raw) => String(raw ?? '').trim().replace(/^bearer\s+/i, '').trim()

/** What a check of this address finds, by the words in it. */
function sampleServer(address) {
  const has = (word) => address.toLowerCase().includes(word)
  const formats = has('messages') || has(':4000') ? ['messages', 'chat'] : ['chat']
  if (has('offline')) return { failed: 'reach', formats: [], models: [] }
  if (has('badkey')) return { failed: 'key', formats: [], models: [] }
  if (has('nomodels')) return { failed: 'models', formats: [], models: [] }
  if (has('whisper') || has('voice')) return { failed: null, formats: ['transcribe', 'speech'], models: VOICE_MODELS }
  if (has('manymodels')) {
    const models = Array.from({ length: 300 }, (_, i) => model(`sample-model-${i + 1}`, `Sample model ${i + 1}`))
    return { failed: null, formats, models }
  }
  const failed = has('noreply') ? 'reply' : has('notools') ? 'tools' : null
  return { failed, formats, models: has(':11434') ? OLLAMA_MODELS : SERVER_MODELS.map((m) => ({ ...m, tested: false })) }
}

function sampleName(address) {
  if (address.includes(':11434')) return 'Ollama'
  if (address.includes(':1234/')) return 'LM Studio'
  return new URL(address).host
}

/** Where each App stands with a server that answered in `formats`. */
function serverApps(formats, models, failed) {
  const state = (id) => {
    if (!failed && !models.some((m) => m.type === 'chat')) return { state: 'unsupported', reason: 'No chat models here' }
    if (failed) return { state: 'failed' }
    return { state: SPEAKS[id] && !formats.includes(SPEAKS[id]) ? 'translated' : 'ready' }
  }
  return Object.fromEntries(CHAT_APPS.map(([id]) => {
    const found = state(id)
    return [id, { enabled: found.state !== 'unsupported', is_default: false, ...found }]
  }))
}

// Like the daemon (WORKS_IN in models/plans.rs): only Codex runs on a plan today.
function planApps() {
  return Object.fromEntries(CHAT_APPS.map(([id]) => [id, id === 'codex'
    ? { enabled: true, is_default: false, state: 'ready' }
    : { enabled: false, is_default: false, state: 'unsupported', reason: 'Not supported yet' }]))
}

// A fifth of a second of a quiet tone: enough for a player to accept.
function sampleSpeech() {
  const rate = 8000
  const samples = rate / 5
  const wav = Buffer.alloc(44 + samples * 2)
  wav.write('RIFF', 0)
  wav.writeUInt32LE(36 + samples * 2, 4)
  wav.write('WAVEfmt ', 8)
  wav.writeUInt32LE(16, 16)
  wav.writeUInt16LE(1, 20)
  wav.writeUInt16LE(1, 22)
  wav.writeUInt32LE(rate, 24)
  wav.writeUInt32LE(rate * 2, 28)
  wav.writeUInt16LE(2, 32)
  wav.writeUInt16LE(16, 34)
  wav.write('data', 36)
  wav.writeUInt32LE(samples * 2, 40)
  for (let i = 0; i < samples; i += 1) wav.writeInt16LE(Math.round(2000 * Math.sin((i * 440 * 2 * Math.PI) / rate)), 44 + i * 2)
  return wav.toString('base64')
}

/** `checkMs` is one whole check; `signInMs` is how long a sign-in waits before it finishes by itself. */
export function createMockModels({ checkMs = 4000, signInMs = 8000 } = {}) {
  let connections, defaults, checks, accounts, otherAccounts, runs, receipts, removed, sharing, found, moves

  function reset(scenario = 'default', { chatgptSharing = true } = {}) {
    const now = Date.now()
    const day = 86_400_000
    checks = new Map()
    runs = new Map()
    receipts = new Map()
    removed = new Map()
    connections = []
    defaults = { speech_to_text: null, text_to_speech: null, plugins: {} }
    accounts = [{ id: 'work', label: 'Work', status: 'ready' }, { id: 'client', label: 'Client project', status: 'disconnected' }]
    // Codex keeps its list apart: a ChatGPT plan is a connection too.
    otherAccounts = {}
    sharing = chatgptSharing ? { on: true, reason: null } : { on: false, reason: 'Sharing ChatGPT across Apps is off right now.' }
    found = scenario === 'empty' ? [] : [{ name: 'Ollama', base_url: OLLAMA, model_count: OLLAMA_MODELS.length }]
    moves = []
    if (scenario !== 'models') return
    moves.push({ plugin: 'dictation', address: '127.0.0.1:8080', model: 'whisper-1', has_key: true })
    accounts.push({ id: 'chatgpt-personal', label: 'alex@example.test', status: 'ready', auth_kind: 'chatgpt_plan' })
    addPlan(accounts.at(-1), now - 6 * day)
    otherAccounts.claude = [{ id: 'claude-team', label: 'Team', status: 'ready' }, { id: 'claude-old', label: 'Old client', status: 'disconnected' }]
    otherAccounts.kilo = [{ id: 'kilo-work', label: 'Work', status: 'ready' }]
    const mine = server('my-server', 'My server', 'http://localhost:4000/v1', ['messages', 'chat'], SERVER_MODELS, now - 3 * day)
    // Every App state a row can show, on connections a person might have.
    mine.apps.pi.is_default = true
    mine.apps.freehand = { enabled: true, is_default: false, state: 'untested', reason: 'Not tested yet' }
    mine.apps.kilo.enabled = false
    const box = server('gpu-box', 'GPU box', 'http://gpu-offline.local:8000/v1', ['chat'], SERVER_MODELS.slice(0, 2), now - 9 * day)
    fail(box, 'reach', now - 40 * 60_000)
    server('whisper', 'Whisper', 'http://whisper.local:9000/v1', ['transcribe', 'speech'], VOICE_MODELS, now - 2 * day)
    defaults.speech_to_text = { connection_id: 'whisper', model: 'whisper-1' }
    removed.set('old-laptop', 'Old laptop')
  }

  function server(id, name, base_url, formats, models, at) {
    const entry = {
      id, name, kind: 'server', base_url, auth_kind: 'none', has_key: false, enabled: true, formats,
      models: structuredClone(models), apps: serverApps(formats, models, null),
      last_check: { ok: true, at }, created_at: at, updated_at: at,
    }
    connections.push(entry)
    return entry
  }

  function addPlan(account, at = Date.now()) {
    connections.push({
      id: account.id, name: 'ChatGPT', kind: 'chatgpt', auth_kind: 'none', has_key: false, account_label: account.label,
      enabled: true, formats: ['responses'], models: structuredClone(PLAN_MODELS), apps: planApps(),
      last_check: { ok: true, at }, created_at: at, updated_at: at,
    })
  }

  function fail(entry, step, at = Date.now()) {
    entry.last_check = { ok: false, failed_step: step, message: FAILURE[step], at }
    for (const app of Object.values(entry.apps)) if (app.state !== 'unsupported') app.state = 'failed'
  }

  const view = (entry) => {
    const copy = structuredClone(entry)
    for (const app of Object.values(copy.apps)) {
      if (app.state === 'failed') app.reason = failedReason(copy.last_check?.failed_step, copy.name)
    }
    if (copy.kind === 'chatgpt' && !sharing.on) {
      for (const [id, app] of Object.entries(copy.apps)) {
        if (id === 'codex') continue
        Object.assign(app, { state: 'unsupported', reason: id === 'opencode' ? 'Sign in to ChatGPT inside OpenCode' : sharing.reason })
      }
    }
    return copy
  }
  const find = (id) => {
    const entry = connections.find((c) => c.id === id)
    if (!entry) throw new Refusal(404, 'No such model connection.')
    return entry
  }
  const touch = (entry) => { entry.updated_at = Date.now(); return view(entry) }
  const chatModels = (entry) => entry.models.filter((m) => m.type === 'chat')

  function drop(id) {
    const entry = find(id)
    connections = connections.filter((c) => c !== entry)
    removed.set(id, entry.name)
    for (const kind of Object.keys(VOICE)) {
      if (defaults[kind]?.connection_id === id) defaults[kind] = null
      for (const [plugin, choices] of Object.entries(defaults.plugins)) {
        if (choices[kind]?.connection_id !== id) continue
        delete choices[kind]
        if (!Object.keys(choices).length) delete defaults.plugins[plugin]
      }
    }
    // The account, its folder and its chats stay; only its sign-in ends.
    const account = accounts.find((a) => a.id === id)
    if (account) account.status = 'disconnected'
    return entry
  }

  // ---- checks ----

  function startCheck(body) {
    const saved = body.connection_id ? find(body.connection_id) : null
    const plan = saved?.kind === 'chatgpt'
    const base_url = plan ? null : saved?.base_url ?? cleanAddress(body.address)
    const key = cleanKey(body.key)
    const sample = plan ? { failed: null, formats: saved.formats, models: saved.models } : sampleServer(base_url)
    // A key put in later is accepted, so Replace key has a way to succeed.
    if (sample.failed === 'key' && saved?.key_replaced) Object.assign(sample, sampleServer(base_url.replace(/badkey/gi, 'key')))
    const chat = sample.models.filter((m) => m.type === 'chat')
    if (body.model && !chat.some((m) => m.id === body.model) && !sample.failed) throw new Refusal(400, `The server does not list ${body.model}.`)
    const tested = body.model ?? chat[0]?.id
    const failed = sample.failed ?? (saved && MODEL_FAILS[body.model]) ?? null
    const check = { id: randomUUID(), startedAt: Date.now(), saved: saved?.id ?? null, failed, onlyModel: failed !== sample.failed, voiceOnly: !sample.failed && !chat.length, settled: false }
    const models = structuredClone(sample.models)
    for (const m of models) {
      if (m.id !== tested || !['tools', null].includes(failed)) continue
      Object.assign(m, { tested: true, tools: !failed })
    }
    check.draft = plan ? null : {
      name: saved?.name ?? sampleName(base_url), kind: 'server', base_url,
      auth_kind: body.auth_kind ?? (key ? 'bearer' : saved?.auth_kind ?? 'none'), has_key: Boolean(key) || Boolean(saved?.has_key),
      enabled: true, formats: sample.formats, models, apps: serverApps(sample.formats, models, sample.failed),
      last_check: { ok: !sample.failed, ...(sample.failed ? { failed_step: sample.failed, message: FAILURE[sample.failed] } : {}), at: check.startedAt + checkMs },
    }
    checks.set(check.id, check)
    return { check_id: check.id }
  }

  // How many steps have finished by now.
  const finished = (check) => Math.min(stepCount(check), Math.floor((Date.now() - check.startedAt) * STEPS.length / checkMs))

  function settleCheck(check, at = finished(check)) {
    if (check.settled || at < stepCount(check)) return
    check.settled = true
    const entry = connections.find((c) => c.id === check.saved)
    if (!entry) return
    if (!check.draft) entry.last_check = { ok: true, at: Date.now() }
    else if (!check.draft.models.length) fail(entry, check.failed)
    else {
      // A new result never turns an App on or off, or loses a type the person set.
      const types = new Map(entry.models.map((m) => [m.id, m.type]))
      const apps = Object.fromEntries(Object.entries(check.draft.apps).map(([id, app]) => [id, {
        ...app, enabled: entry.apps[id]?.enabled ?? app.enabled, is_default: entry.apps[id]?.is_default ?? false,
      }]))
      const known = new Map(entry.models.filter((m) => m.tested).map((m) => [m.id, m]))
      const models = check.draft.models.map((m) => ({ ...(m.tested ? m : known.get(m.id) ?? m), type: types.get(m.id) ?? m.type }))
      Object.assign(entry, { apps, models, formats: check.draft.formats })
      // One model that fails says nothing about the others.
      if (!check.onlyModel) entry.last_check = check.draft.last_check
    }
    entry.updated_at = Date.now()
  }
  const settleChecks = () => { for (const check of checks.values()) settleCheck(check) }
  // How many steps run: a failure ends the check, and voice needs no reply.
  const stepCount = (check) => (check.failed ? STEPS.indexOf(check.failed) + 1 : check.voiceOnly ? 3 : STEPS.length)

  function checkView(id) {
    const check = checks.get(id)
    if (!check) throw new Refusal(404, 'That check is no longer here. Start it again.')
    const count = stepCount(check)
    const at = finished(check)
    settleCheck(check, at)
    const done = at >= count
    const steps = STEPS.map((step, i) => {
      if (i >= count) return { id: step, state: done ? 'skipped' : 'pending' }
      if (i > at) return { id: step, state: 'pending' }
      if (i === at) return { id: step, state: 'running' }
      return step === check.failed ? { id: step, state: 'failed', message: FAILURE[step] } : { id: step, state: 'ok' }
    })
    return { steps, done, draft: done ? (check.draft ? view(check.draft) : draftOf(check.saved)) : null }
  }
  function draftOf(id) {
    const entry = connections.find((c) => c.id === id)
    if (!entry) return null
    const { id: _id, created_at: _created, updated_at: _updated, ...draft } = view(entry)
    return draft
  }

  // ---- saved connections ----

  function applyApps(entry, patch = {}) {
    for (const [id, change] of Object.entries(patch ?? {})) {
      const app = entry.apps[id]
      if (!app) throw new Refusal(400, `RMA has no App called ${id}.`)
      if (view(entry).apps[id].state === 'unsupported' && (change.enabled || change.is_default)) {
        throw new Refusal(409, `${entry.name} doesn't work in ${APP_NAME.get(id)}.`)
      }
      if (change.is_default && entry.kind === 'chatgpt') throw new Refusal(409, "A ChatGPT plan can't be an App's default.")
      if (typeof change.enabled === 'boolean') app.enabled = change.enabled
      if (change.is_default) {
        if (!app.enabled) throw new Refusal(409, `Turn on ${APP_NAME.get(id)} for ${entry.name} first.`)
        for (const other of connections) if (other.apps[id]) other.apps[id].is_default = false
      }
      if (typeof change.is_default === 'boolean') app.is_default = change.is_default
      if (!app.enabled) app.is_default = false
    }
  }

  function save(body) {
    const check = checks.get(body.check_id)
    if (!check?.draft || check.saved) throw new Refusal(404, 'That check is no longer here. Start it again.')
    if (!checkView(check.id).done) throw new Refusal(409, 'Wait for the check to finish.')
    const name = String(body.name ?? '').trim()
    if (!name) throw new Refusal(400, 'Give this connection a name.')
    const now = Date.now()
    const entry = { ...structuredClone(check.draft), id: randomUUID(), name, created_at: now, updated_at: now }
    if (check.failed && body.use_anyway) {
      for (const app of Object.values(entry.apps)) Object.assign(app, { state: 'untested', reason: 'Not tested yet' })
    }
    applyApps(entry, body.apps)
    connections.push(entry)
    checks.delete(check.id)
    return view(entry)
  }

  function patch(id, body) {
    const entry = find(id)
    // Work on a copy, so a refused change leaves nothing half done.
    const next = structuredClone(entry)
    if (body.name !== undefined) {
      next.name = String(body.name).trim()
      if (!next.name) throw new Refusal(400, 'Give this connection a name.')
    }
    for (const [modelId, type] of Object.entries(body.model_types ?? {})) {
      const found = next.models.find((m) => m.id === modelId)
      if (!found || !TYPES.includes(type)) throw new Refusal(400, 'That model or model type is not known.')
      found.type = type
    }
    applyApps(next, body.apps)
    if (typeof body.enabled === 'boolean') next.enabled = body.enabled
    Object.assign(entry, next)
    return touch(entry)
  }

  function setKey(id, body) {
    const entry = find(id)
    if (entry.kind !== 'server') throw new Refusal(409, 'Sign in to ChatGPT again instead.')
    if (!cleanKey(body.key)) throw new Refusal(400, 'Enter a key.')
    Object.assign(entry, { has_key: true, auth_kind: body.auth_kind ?? (entry.auth_kind === 'none' ? 'bearer' : entry.auth_kind) })
    // Not listed, so it can never reach an answer; the key itself is not kept.
    Object.defineProperty(entry, 'key_replaced', { value: true, configurable: true })
    return touch(entry)
  }

  // ---- voice ----

  function setDefault({ kind, plugin, choice }) {
    if (!VOICE[kind]) throw new Refusal(400, 'Choose speech to text or text to speech.')
    if (choice) {
      const entry = find(choice.connection_id)
      if (!entry.models.some((m) => m.id === choice.model && m.type === kind)) throw new Refusal(400, `${entry.name} has no ${VOICE[kind]} model called ${choice.model}.`)
    }
    const value = choice ? { connection_id: choice.connection_id, model: choice.model } : null
    if (!plugin) defaults[kind] = value
    else if (value) (defaults.plugins[plugin] ??= {})[kind] = value
    else if (defaults.plugins[plugin]) {
      delete defaults.plugins[plugin][kind]
      if (!Object.keys(defaults.plugins[plugin]).length) delete defaults.plugins[plugin]
    }
    return structuredClone(defaults)
  }

  /** The server an older Dictation kept in its own settings becomes a connection, after a click. */
  function moveServer({ plugin }) {
    const offer = moves.find((entry) => entry.plugin === plugin)
    if (!offer) throw new Refusal(409, 'There is no server left to move to Models.')
    const entry = server(randomUUID(), 'Dictation server', `http://${offer.address}/v1`, ['transcribe'],
      [{ id: offer.model, name: offer.model, type: 'speech_to_text', tested: false }], Date.now())
    Object.assign(entry, { has_key: offer.has_key, auth_kind: offer.has_key ? 'bearer' : 'none' })
    moves = moves.filter((other) => other !== offer)
    const chosen = setDefault({ kind: 'speech_to_text', plugin, choice: { connection_id: entry.id, model: offer.model } })
    return { connection: view(entry), defaults: chosen }
  }

  function voiceModel(plugin, kind, { asked = false } = {}) {
    const choice = defaults.plugins[plugin]?.[kind] ?? defaults[kind]
    const entry = choice && connections.find((c) => c.id === choice.connection_id && c.enabled)
    const picked = entry?.models.find((m) => m.id === choice.model && m.type === kind)
    if (!picked) throw new Refusal(409, `No ${VOICE[kind]} model is set.`, { code: 'no_model', kind })
    if (!asked) picked.tested = true
    return picked.name
  }

  // ---- what a chat runs through ----

  /** Why this chat cannot start a turn, or null. It never moves to another source by itself. */
  function blocked({ endpoint_id: id, harness }) {
    if (!id) return null
    const stored = connections.find((c) => c.id === id)
    if (!stored) return `${removed.get(id) ?? 'The model source'} was removed. Choose another model for this chat.`
    const entry = view(stored)
    const app = entry.apps[harness]
    const appName = APP_NAME.get(harness) ?? harness
    if (!entry.enabled) return `${entry.name} is turned off. Turn it on in Models, or choose another model.`
    if (!app?.enabled) return `${entry.name} is turned off for ${appName}. Turn it on in Models, or choose another model.`
    if (app.state === 'failed') return app.reason
    return PICKABLE.includes(app.state) ? null : `${entry.name} doesn't work in ${appName}: ${app.reason ?? LIMIT}.`
  }

  /**
   * The source and model a chat gets. No id takes the App's default only when
   * `useDefault` is set (a new chat); 'app' is always the App's own.
   */
  function bind(harness, id, wanted, { useDefault = false } = {}) {
    const picked = id && id !== 'app' ? id
      : !id && useDefault ? connections.find((c) => c.enabled && c.apps[harness]?.enabled && c.apps[harness].is_default)?.id : null
    if (!picked) return { endpoint_id: null, model: wanted || null }
    const why = blocked({ endpoint_id: picked, harness })
    if (why) throw new Refusal(409, why)
    const entry = find(picked)
    if (wanted && entry.models.some((m) => m.id === wanted && m.type !== 'chat')) throw new Refusal(409, `${wanted} is a voice model.`)
    return { endpoint_id: picked, model: wanted || chatModels(entry)[0]?.id || null }
  }

  /**
   * A reply came back, so the model counts as tested. Its App does not: only a
   * check tries a tool, as in the real app. Answers what to call the source.
   */
  function replied({ endpoint_id: id, model: used }) {
    const entry = id && connections.find((c) => c.id === id)
    if (!entry) return null
    const found = entry.models.find((m) => m.id === used)
    if (found) found.tested = true
    return { source: entry.name, model: found?.name ?? used }
  }

  // ---- the older per-App routes, on top of the same connections ----

  const legacy = (entry, harness) => ({
    id: entry.id, harness, name: entry.name, base_url: entry.base_url, auth_kind: entry.auth_kind, has_key: entry.has_key,
    ...(chatModels(entry)[0] ? { default_model: chatModels(entry)[0].id } : {}),
    enabled: entry.enabled && entry.apps[harness].enabled, is_default: entry.apps[harness].is_default,
    created_at: entry.created_at, updated_at: entry.updated_at,
  })
  function legacyApp(entry) {
    return CHAT_APPS.map(([id]) => id).find((id) => entry.apps[id].enabled) ?? 'claude'
  }
  function legacyList(harness) {
    return connections
      .filter((c) => c.kind === 'server' && (harness ? c.apps[harness] && c.apps[harness].state !== 'unsupported' : chatModels(c).length))
      .map((c) => legacy(c, harness ?? legacyApp(c)))
  }
  function legacySave(body) {
    if (!APP_NAME.has(body.harness)) throw new Refusal(400, 'This App has no model endpoints.')
    const base_url = cleanAddress(body.base_url)
    const sample = sampleServer(base_url)
    let entry = connections.find((c) => c.id === body.id)
    if (!entry) {
      entry = server(randomUUID(), body.name, base_url, sample.formats, sample.models, Date.now())
      // An endpoint belonged to one App, so no other App gets it unasked.
      for (const [id, app] of Object.entries(entry.apps)) Object.assign(app, { enabled: id === body.harness, state: 'untested', reason: 'Not tested yet' })
      delete entry.last_check
    }
    Object.assign(entry, { name: String(body.name ?? '').trim() || entry.name, base_url, auth_kind: body.auth_kind ?? entry.auth_kind })
    entry.has_key = entry.auth_kind !== 'none' && (Boolean(cleanKey(body.key)) || entry.has_key)
    applyApps(entry, { [body.harness]: { enabled: body.enabled !== false, ...(body.enabled !== false ? { is_default: body.is_default === true } : {}) } })
    entry.updated_at = Date.now()
    return legacy(entry, body.harness)
  }
  function legacyModels(id) {
    const entry = find(id)
    if (['reach', 'key', 'models'].includes(entry.last_check?.failed_step)) throw new Refusal(502, `endpoint '${entry.name}': ${entry.last_check.message}`)
    return chatModels(entry).map((m) => ({ endpoint_id: id, endpoint_name: entry.name, model: m.id, display_name: m.name }))
  }

  // ---- App accounts and sign-in ----

  const accountsOf = (app) => (app === 'codex' ? accounts : otherAccounts[app] ??= [])
  const setAccounts = (app, list) => {
    if (app === 'codex') accounts = list
    else otherAccounts[app] = list
  }

  const signInLines = ({ method, app, account }) => {
    const authorize = (path, host) => `https://auth.openai.com${path}?response_type=code&client_id=rma-mock-preview&redirect_uri=${encodeURIComponent(`http://${host}:1455/auth/callback`)}`
    if (method === 'chatgpt_plan') return [authorize('/api/accounts/authorize', '127.0.0.1')]
    if (method === 'browser_oauth') return [authorize('/oauth/authorize', 'localhost')]
    if (method === 'device_code') return ['https://auth.openai.com/codex/device', 'MOCK-1234']
    if (app === 'muse') return ['Sign in with your Meta account', 'https://signin.example.test/device', 'Enter this one-time code: MOCK-1234']
    const open = 'Open this page to sign in: https://signin.example.test/authorize'
    if (account && WAITS_HERE.has(app)) return [`${open}?redirect_uri=${encodeURIComponent(ENDS_ON)}&state=mock`]
    return account && APP_ACCOUNTS[app].sign_in === 'paste' ? [open, 'Paste the code from that page here.'] : [open]
  }

  function runView(run) {
    if (!run.done && Date.now() - run.startedAt >= signInMs) finish(run)
    // The real run needs a moment before it has an address to offer.
    const ready = Date.now() - run.startedAt >= Math.min(900, signInMs / 4)
    return {
      running: !run.done, ...(run.method ? { method: run.method } : {}), run_id: run.id,
      ...(run.account && WAITS_HERE.has(run.app) ? { pastes_address: true } : {}),
      ...(ready && !run.done && run.app === 'muse' ? { takes_key: true } : {}),
      // An account's lines go once its run has ended.
      lines: ready && !(run.account && run.done) ? signInLines(run) : [], ...(run.done ? { done: run.done } : {}),
    }
  }
  function finish(run) {
    run.done = { ok: true, text: 'Signed in.' }
    const account = accountsOf(run.app).find((a) => a.id === run.account)
    if (!account) return
    account.status = 'ready'
    if (run.method !== 'chatgpt_plan') return
    account.auth_kind = 'chatgpt_plan'
    if (!connections.some((c) => c.id === account.id)) addPlan(account)
  }
  const settleRuns = () => { for (const run of runs.values()) runView(run) }

  function startRun(app, account, method) {
    if (method && app !== 'codex') throw new Refusal(400, 'This App has one way to sign in.')
    const typed = app === 'codex' ? method ?? 'device_code' : null
    if (typed === 'chatgpt_plan' && !account) throw new Refusal(400, 'A ChatGPT plan needs a named account.')
    if (account && !accountsOf(app).some((a) => a.id === account)) throw new Refusal(404, 'App account does not exist.')
    if (account && APP_ACCOUNTS[app].sign_in === 'key') throw new Refusal(409, 'Add a key to this account instead.')
    const run = { id: randomUUID(), app, account, method: typed, startedAt: Date.now(), done: null }
    runs.set(run.id, run)
    return runView(run)
  }
  const stopRun = (run) => {
    run.done ??= { ok: false, text: run.method ? 'Sign-in cancelled.' : 'stopped' }
    return runView(run)
  }
  /** The stand-in page's answer: it settles the newest sign-in still open. */
  function answerSignIn(allow) {
    const run = [...runs.values()].reverse().find((r) => !runView(r).done)
    if (!run) return false
    if (allow) finish(run)
    else stopRun(run)
    return true
  }

  function signInRoute(method, path, body) {
    let m = path.match(/^\/harnesses\/([^/]+)\/signin(?:\/(stop|input))?$/)
    if (m) {
      const [, app, action] = m
      if (method === 'POST' && !action) return startRun(app, null, body.method)
      const run = [...runs.values()].reverse().find((r) => r.app === app && !r.account)
      if (!run) throw new Refusal(404, 'No sign-in is running.')
      if (method === 'POST' && action === 'input') finish(run)
      if (method === 'POST' && action === 'stop') return stopRun(run)
      return runView(run)
    }
    m = path.match(/^\/harnesses\/([^/]+)\/accounts(?:\/([^/]+)(?:\/(models|signin|remove|key)(?:\/([^/]+)(?:\/(stop|input))?)?)?)?$/)
    if (!m) return undefined
    const [, app, id, action, runId, runAction] = m
    const support = APP_ACCOUNTS[app]
    if (!support?.supported) throw new Refusal(409, support?.reason ?? 'This App cannot have added accounts.')
    const list = accountsOf(app)
    const done = (account) => ({ request_id: body.request_id, status: 'completed', result: { ...account } })
    if (!id && method === 'GET') return { accounts: structuredClone(list), actions: ['delete', 'reorder'] }
    if (id === 'order' && !action && method === 'POST') {
      // Named accounts swap places among themselves; the rest stay put.
      const named = body.accounts.map((n) => list.find((a) => a.id === n)).filter(Boolean)
      const next = [...named]
      setAccounts(app, list.map((a) => (named.includes(a) ? next.shift() : a)))
      return { ...done(null), result: structuredClone(accountsOf(app)) }
    }
    if (!id && method === 'POST') {
      const label = String(body.label ?? '').trim()
      if (!label) throw new Refusal(400, 'Name this account.')
      if (list.some((a) => a.label.toLowerCase() === label.toLowerCase())) {
        throw new Refusal(409, `Another ${APP_NAME.get(app) ?? app} account has this name. Choose a different one.`)
      }
      const account = { id: randomUUID(), label, status: 'disconnected' }
      list.push(account)
      return done(account)
    }
    const account = list.find((a) => a.id === id)
    if (!account) throw new Refusal(404, 'App account does not exist.')
    if (!action && method === 'PATCH') {
      const entry = connections.find((c) => c.id === id)
      if (body.label) {
        account.label = String(body.label).trim()
        if (entry) entry.account_label = account.label
      }
      if (body.disconnect) {
        account.status = 'disconnected'
        if (entry) drop(id)
      }
      return done(account)
    }
    if (action === 'remove' && method === 'POST') {
      setAccounts(app, list.filter((a) => a.id !== id))
      if (connections.some((c) => c.id === id)) drop(id)
      return done({ ...account, status: 'deleted' })
    }
    if (action === 'key' && method === 'PUT') {
      if (support.sign_in !== 'key') throw new Refusal(409, 'This App does not sign in with a key.')
      if (!String(body.key ?? '').trim()) throw new Refusal(400, 'Enter the key.')
      if (support.key.extra?.required && !String(body.extra ?? '').trim()) throw new Refusal(400, `Enter the ${support.key.extra.label}.`)
      // The key itself is dropped at once.
      account.status = 'ready'
      return done(account)
    }
    if (action === 'models' && method === 'GET') {
      if (!support.models) throw new Refusal(409, `${APP_NAME.get(app) ?? app} lists its models for its own sign-in only.`)
      if (account.status !== 'ready') throw new Refusal(409, `Reconnect the account ‘${account.label}’ to continue.`)
      const listed = ACCOUNT_MODELS[app] ?? PLAN_MODELS.map((m) => [m.id, m.name])
      return listed.map(([model, display_name], i) => ({ model, display_name, is_default: i === 0, reasoning_efforts: ['low', 'medium', 'high'] }))
    }
    if (action === 'signin' && !runId && method === 'POST') return startRun(app, id, body.method)
    const run = runs.get(runId)
    if (action !== 'signin' || run?.account !== id) throw new Refusal(404, 'No sign-in is running.')
    if (method === 'POST' && runAction === 'input') {
      if (support.sign_in !== 'paste') throw new Refusal(409, 'This sign-in takes no code.')
      if (!String(body.line ?? '').trim()) throw new Refusal(400, 'Paste the code first.')
      if (WAITS_HERE.has(app) && !String(body.line).startsWith(`${ENDS_ON}?`)) {
        throw new Refusal(409, 'Paste the whole address your browser shows after you sign in.')
      }
      finish(run)
    }
    return runAction === 'stop' && method === 'POST' ? stopRun(run) : runView(run)
  }

  // ---- routes ----

  function perform(method, path, query, body) {
    let m
    if (path === '/connections' && method === 'GET') return { connections: connections.map(view), chatgpt_sharing: { ...sharing } }
    if (path === '/connections/detect' && method === 'POST') {
      return { servers: found.filter((s) => !connections.some((c) => c.base_url === s.base_url)) }
    }
    if (path === '/connections/checks' && method === 'POST') return startCheck(body)
    if ((m = path.match(/^\/connections\/checks\/([^/]+)$/)) && method === 'GET') return checkView(decodeURIComponent(m[1]))
    if (path === '/connections' && method === 'POST') return save(body)
    if ((m = path.match(/^\/connections\/([^/]+)$/))) {
      const id = decodeURIComponent(m[1])
      if (method === 'PATCH') return patch(id, body)
      if (method === 'DELETE') { drop(id); return { removed: id } }
    }
    if ((m = path.match(/^\/connections\/([^/]+)\/key$/)) && method === 'POST') return setKey(decodeURIComponent(m[1]), body)
    if (path === '/model-defaults' && method === 'GET') return structuredClone(defaults)
    if (path === '/model-defaults' && method === 'PUT') return setDefault(body)
    if (path === '/model-defaults/moves' && method === 'GET') return { offers: structuredClone(moves) }
    if (path === '/model-defaults/moves' && method === 'POST') return moveServer(body)
    if ((m = path.match(/^\/plugins\/([^/]+)\/voice\/(speech_to_text|text_to_speech)$/)) && method === 'GET') {
      return { model: voiceModel(decodeURIComponent(m[1]), m[2], { asked: true }) }
    }
    if ((m = path.match(/^\/plugins\/([^/]+)\/(transcribe|speak)$/)) && method === 'POST') {
      const plugin = decodeURIComponent(m[1])
      if (m[2] === 'transcribe') {
        if (!body.audio) throw new Refusal(400, 'There is no audio to write down.')
        return { text: 'This is a sample transcription from the preview.', model: voiceModel(plugin, 'speech_to_text') }
      }
      if (!String(body.text ?? '').trim()) throw new Refusal(400, 'There is no text to read.')
      return { audio: sampleSpeech(), mime: 'audio/wav', model: voiceModel(plugin, 'text_to_speech') }
    }
    if (path === '/model-endpoints' && method === 'GET') return legacyList(query.get('harness'))
    if (path === '/model-endpoints' && method === 'POST') return legacySave(body)
    if (path === '/model-endpoints/default' && method === 'POST') {
      if (body.id) {
        applyApps(find(body.id), { [body.harness]: { is_default: true } })
        return legacy(find(body.id), body.harness)
      }
      for (const entry of connections) if (entry.apps[body.harness]) entry.apps[body.harness].is_default = false
      return null
    }
    if ((m = path.match(/^\/model-endpoints\/([^/]+)(?:\/(enabled|models))?$/))) {
      const id = decodeURIComponent(m[1])
      if (m[2] === 'models' && method === 'GET') return legacyModels(id)
      if (m[2] === 'enabled' && method === 'POST') {
        patch(id, { enabled: body.enabled === true })
        return legacy(find(id), legacyApp(find(id)))
      }
      if (!m[2] && method === 'DELETE') { drop(id); return { removed: id } }
    }
    return signInRoute(method, path, body)
  }

  const NEEDS_REQUEST_ID = /^\/(connections(?!\/(detect|checks)\b)|model-defaults|model-endpoints)/

  /** Whether a chat, bot or rule may name this account. */
  const hasAccount = (app, id) => accountsOf(app).some((account) => account.id === id && account.status === 'ready')

  /** An answer for these routes, or undefined when the route is not one of them. A refusal throws. */
  function route(method, path, query, body) {
    settleChecks()
    settleRuns()
    const mutation = method !== 'GET' && NEEDS_REQUEST_ID.test(path)
    const requestId = body.request_id ?? query.get('request_id')
    if (mutation && !requestId) throw new Refusal(400, 'request_id is required')
    // A repeated request is answered from its receipt, never done twice.
    if (mutation && receipts.has(requestId)) return structuredClone(receipts.get(requestId))
    const answer = perform(method, path, query, body)
    if (mutation && answer !== undefined) receipts.set(requestId, structuredClone(answer))
    return answer
  }

  reset()
  return { reset, route, bind, blocked, replied, answerSignIn, hasAccount }
}

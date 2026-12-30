// The providers an App can use, as one list. Sign-ins, saved keys and servers
// that were set up are three places in its files, and one line each here.

import { apiKeyStatus, getIn, olderProviders, providersMap, setIn } from './app-settings.js'

const NAMES = {
  openai: 'OpenAI', anthropic: 'Anthropic', google: 'Google Gemini', openrouter: 'OpenRouter', xai: 'xAI',
  groq: 'Groq', deepseek: 'DeepSeek', mistral: 'Mistral', opencode: 'OpenCode Zen',
}
const VARIABLES = { openai: 'OPENAI_API_KEY', anthropic: 'ANTHROPIC_API_KEY', openrouter: 'OPENROUTER_API_KEY' }
// The providers each App knows by name, so a key is all they need. Freehand
// keeps its keys by the name of a variable.
const KEYED = {
  opencode: ['openai', 'anthropic', 'google', 'openrouter', 'xai', 'groq', 'deepseek', 'mistral'],
  pi: ['openai', 'anthropic', 'google', 'openrouter', 'xai', 'groq', 'mistral'],
  freehand: ['openai', 'anthropic', 'openrouter'],
}

const count = (n, one) => `${n} ${n === 1 ? one : `${one}s`}`
const isMap = (value) => Boolean(value) && typeof value === 'object' && !Array.isArray(value)

/** What "Add" offers. `key:` asks for a key alone, `preset:` starts a server's entry. */
export function addChoices(appId, { signIn, find }) {
  const own = 'In its own config'
  return [
    ...(signIn ? [{ id: 'sign-in', name: 'ChatGPT', detail: 'Sign in with your plan', group: 'Sign in' }] : []),
    ...KEYED[appId].map((id) => ({ id: `key:${appId === 'freehand' ? VARIABLES[id] : id}`, name: NAMES[id], group: 'With a key' })),
    { id: 'key:', name: appId === 'freehand' ? 'Another key' : 'Another provider', group: 'With a key' },
    ...(find ? [{ id: 'find', name: 'Your own server', detail: 'Ollama, LM Studio or any address', group: 'A server' }] : []),
    { id: 'preset:ollama', name: 'Ollama', group: own },
    { id: 'preset:lmstudio', name: 'LM Studio', group: own },
    ...(appId === 'freehand' ? [{ id: 'preset:openrouter', name: 'OpenRouter', group: own }] : []),
    { id: 'preset:openai-compatible', name: 'OpenAI compatible', group: own },
    { id: 'preset:anthropic-compatible', name: 'Anthropic compatible', group: own },
    { id: 'blank', name: 'Something else', group: own },
  ]
}

export const providerName = (id) => NAMES[id] ?? NAMES[Object.keys(VARIABLES).find((name) => VARIABLES[name] === id)] ?? id

/** Only a key for a provider the App knows: there is no server here to edit. */
const onlyKey = (entry) => isMap(entry) && Object.keys(entry).every((key) => key === 'settings') &&
  Object.keys(entry.settings ?? {}).every((key) => key === 'apiKey')

export function providerOn(settings, id) {
  const only = settings?.enabled_providers
  return !(settings?.disabled_providers ?? []).includes(id) && (!Array.isArray(only) || !only.length || only.includes(id))
}

export function setProviderOn(settings, id, on) {
  const off = (settings?.disabled_providers ?? []).filter((each) => each !== id)
  if (!on) off.push(id)
  const next = setIn(settings, ['disabled_providers'], off.length ? off : undefined)
  const only = settings?.enabled_providers
  return on && Array.isArray(only) && only.length && !only.includes(id) ? setIn(next, ['enabled_providers'], [...only, id]) : next
}

/** One row per provider, with everything that lets the App use it. */
export function providerRows(appId, { settings, modelsConfig, view }) {
  const rows = new Map()
  const at = (id) => {
    if (!rows.has(id)) rows.set(id, { id, name: providerName(id), accounts: [], keys: [], entry: null, older: false })
    return rows.get(id)
  }
  const auth = view?.auth ?? {}
  for (const account of auth.accounts ?? []) at(account.provider || 'openai').accounts.push(account)
  if (!auth.accounts?.length && auth.chatgpt_signed_in) at('openai').accounts.push({ id: null, provider: 'openai', label: 'ChatGPT', active: true })
  for (const [id, entry] of Object.entries(providersMap(appId, settings, modelsConfig))) {
    if (onlyKey(entry) && !entry.settings?.apiKey) continue
    const row = at(id)
    if (!onlyKey(entry)) row.entry = entry ?? {}
    if (entry?.name) row.name = entry.name
  }
  if (appId === 'opencode') {
    for (const [id, entry] of Object.entries(olderProviders(settings))) {
      const row = at(id)
      if (!row.entry) Object.assign(row, { older: true, name: entry?.name || row.name, models: Object.keys(entry?.models ?? {}).length })
    }
  }
  for (const key of auth.api_keys ?? []) at(key.provider || key.name).keys.push(key)
  return [...rows.values()].map((row) => ({
    ...row,
    active: appId === 'freehand' && settings?.active_connection === row.id,
    on: appId !== 'opencode' || providerOn(settings, row.id),
    detail: rowDetail(appId, row),
  }))
}

function rowDetail(appId, { accounts, keys, entry, older, models: olderModels }) {
  const models = older ? olderModels : Array.isArray(entry?.models) ? entry.models.length : Object.keys(entry?.models ?? {}).length
  const inUse = accounts.find((account) => account.active) ?? accounts[0]
  const key = apiKeyStatus(appId, appId === 'pi' ? entry?.apiKey : getIn(entry, ['settings', 'apiKey']))
  return [
    accounts.length > 1 ? count(accounts.length, 'sign-in') : inUse && (inUse.label || 'Signed in'),
    keys.length || key.kind === 'saved' || key.kind === 'unsaved' ? 'Key saved' : key.kind === 'env' ? key.label : null,
    models ? count(models, 'model') : null,
    entry?.config?.model,
  ].filter(Boolean).join(' · ')
}

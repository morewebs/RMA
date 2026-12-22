// The rules of a provider and model picker for an answers-only chat. Adapted
// from Coucou (MIT, see THIRD-PARTY_NOTICES.md). Nothing draws them yet: the
// background service has no routes for providers or their models.

import { t } from './i18n/index.js'

/** `provider:model`. Only the first colon splits: local model names carry tags. */
export function splitModel(value) {
  const text = String(value ?? '')
  const at = text.indexOf(':')
  return at < 0 ? { provider: '', model: text } : { provider: text.slice(0, at), model: text.slice(at + 1) }
}

export const joinModel = (provider, model) => `${provider}:${model ?? ''}`

export function pickModel({ prefer, defaultModel }, offered, current) {
  if (!offered.length) return null
  if (offered.includes(current)) return current
  const preferred = prefer ? offered.find((id) => id.includes(prefer)) : undefined
  if (preferred) return preferred
  return offered.includes(defaultModel) ? defaultModel : offered[0]
}

/** The model to save once a list arrives, or null to leave the choice alone. */
export function keptModel(provider, offered, current, { plan = false } = {}) {
  if (plan && provider.id !== 'anthropic') return null
  return pickModel(provider, offered, current)
}

/** `tool` is the command line tool answering on the person's plan, if one is. */
export function chipLabel({ provider, model, tool = null }) {
  if (tool) return provider === 'anthropic' && model ? `${model} · ${tool}` : tool
  return model || t('Choose a model')
}

/**
 * Model lists as a picker asks for them. `load` resolves `{ models }` or
 * `{ error }`, or null when a later request or `close` made it stale. Cloud
 * lists are kept per provider and plan; a server's models change under it, so
 * it is asked every time.
 */
export function createModelLists(fetchModels) {
  const cache = new Map()
  let ticket = 0
  return {
    async load({ id, plan = false, server = false }) {
      const mine = ++ticket
      const key = `${id}:${plan}`
      if (!server && cache.has(key)) return { models: cache.get(key) }
      try {
        const models = await fetchModels(id)
        if (!server) cache.set(key, models)
        return mine === ticket ? { models } : null
      } catch (error) {
        return mine === ticket ? { error } : null
      }
    },
    close() {
      ticket++
    },
  }
}

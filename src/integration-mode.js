// Whether Apps run with RMA's tools. The daemon calls the two states
// "standard" and "direct"; Settings > Apps shows one switch. Pure - no React,
// no DOM - so every view and test shares one source of truth.

import { FEATURES } from './features/views.js'

export const DEFAULT_INTEGRATION_LEVEL = 'standard'

// Anything else reads as the default. An older daemon can still say "ultra",
// a level that only ever added a label.
const VALID_LEVELS = new Set(['direct', DEFAULT_INTEGRATION_LEVEL])

export const DIRECT_HIDDEN_SIDEBAR_TOOLS = new Set([
  'bots',
  'board',
  'automations',
  'skills',
  // Feature views whose manifest says `directHidden`: RMA tools, off in Direct.
  ...FEATURES.directHidden,
])

export function normalizeIntegrationLevel(value) {
  if (typeof value !== 'string') return DEFAULT_INTEGRATION_LEVEL
  const normalized = value.trim().toLowerCase()
  return VALID_LEVELS.has(normalized) ? normalized : DEFAULT_INTEGRATION_LEVEL
}

export function integrationLevelOf(capabilities) {
  return normalizeIntegrationLevel(capabilities?.integration_level)
}

export function isDirectMode(capabilities) {
  return integrationLevelOf(capabilities) === 'direct'
}

export function allowsIntegrations(capabilities) {
  return !isDirectMode(capabilities)
}

export function visibleToolsForMode(tools, capabilities) {
  if (!Array.isArray(tools)) return []
  if (!isDirectMode(capabilities)) return tools
  return tools.filter((id) => !DIRECT_HIDDEN_SIDEBAR_TOOLS.has(id))
}

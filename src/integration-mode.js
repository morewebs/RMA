// RMA integration modes (Direct, Standard, Ultra). Pure - no React, no DOM -
// so every view and test shares one source of truth.

import { FEATURES } from './features/views.js'

export const DEFAULT_INTEGRATION_LEVEL = 'standard'

export const INTEGRATION_LEVELS = [
  {
    id: 'direct',
    label: 'Direct',
    tagline: 'Straight to your coding App with remote access only.',
    summary:
      'Turns off RMA tools, plugins, agent delegation, and in-chat App switching. Choose which App starts each new chat, then chat normally.',
    highlights: [
      'Pick your App when starting a chat; locked once the chat begins',
      'No RMA MCP server, plugin tools, or cross-App agents injected',
      'Keeps remote access, mobile pairing, projects, and native App config',
    ],
  },
  {
    id: 'standard',
    label: 'Standard',
    badge: 'Default',
    tagline: 'Full RMA integrations across your coding Apps.',
    summary:
      'Enables in-chat App switching, cross-App agent delegation, built-in browser tools, MCP servers, bots, and scoped plugins.',
    highlights: [
      'Switch Apps mid-chat while carrying conversation context',
      'Agents can delegate work to other Apps and use approved tools',
      'Scoped plugins, bots, automations, and browser controls enabled',
    ],
  },
  {
    id: 'ultra',
    label: 'Ultra',
    tagline: 'Maximum agent and plugin control for power users.',
    summary:
      'Unlocks expanded agent autonomy, deeper plugin orchestration, and full cross-App control on top of Standard.',
    highlights: [
      'Everything in Standard plus expanded plugin and workspace control',
      'Broader agent tool budgets and autonomous cross-App orchestration',
      'Quiet Ultra indicator in the title bar so elevated control stays visible',
    ],
  },
]

const VALID_LEVELS = new Set(INTEGRATION_LEVELS.map((level) => level.id))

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

export function isUltraMode(capabilities) {
  return integrationLevelOf(capabilities) === 'ultra'
}

export function allowsIntegrations(capabilities) {
  return !isDirectMode(capabilities)
}

export function visibleToolsForMode(tools, capabilities) {
  if (!Array.isArray(tools)) return []
  if (!isDirectMode(capabilities)) return tools
  return tools.filter((id) => !DIRECT_HIDDEN_SIDEBAR_TOOLS.has(id))
}

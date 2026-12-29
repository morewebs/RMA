// What the island may answer. An approval given here is given from a small
// card, so it must show what is being allowed, and must have been on screen
// long enough to have been seen.

import { isBrowserTool } from '../../browser-tools.js'
import { machineAsk } from '../../decision-text.js'
import { t } from '../../i18n/index.js'
import { isTeamTool } from '../../team.js'

export const GUARD_MS = 600

/** Whether a card shown at `shownAt` takes answers yet. */
export const armed = (shownAt, now) => shownAt != null && now - shownAt >= GUARD_MS

/** Whether the card can show what saying yes would do. */
export function answerable({ input, toolName, request = null }) {
  // A plan is pages long, and belongs in the chat.
  if (toolName === 'ExitPlanMode') return false
  if (isTeamTool(toolName) || isBrowserTool(toolName) || String(toolName ?? '').startsWith('mcp__')) return true
  if (machineAsk({ request })) return true
  if (typeof input === 'string') return input.trim() !== ''
  if (!input || typeof input !== 'object') return false
  // Codex asks to change files without saying which in some requests.
  if (toolName === 'fileChange') return Array.isArray(input.files) && input.files.length > 0
  return Object.keys(input).some((key) => key !== 'reason' && key !== 'description')
}

export const readFirst = (toolName) => (toolName === 'ExitPlanMode'
  ? t('Open the chat to read the plan.')
  : t('Open the chat to see what this changes.'))

// Coucou's order: the field that says what is touched leads.
const TARGETS = ['command', 'file_path', 'path', 'url', 'query', 'pattern', 'prompt']
const plain = (value) => {
  if (typeof value === 'string') return value.trimEnd()
  if (Array.isArray(value) && value.every((v) => typeof v === 'string')) return value.join(', ')
  return JSON.stringify(value)
}

/** What a request wants to do, as lines to read: the target, then the rest. */
export function askedText(input) {
  if (typeof input === 'string') return input
  const lead = [...TARGETS, 'resources', 'files'].find((key) => input[key] != null)
  return [
    ...(lead ? [plain(input[lead])] : []),
    ...Object.entries(input).filter(([key]) => key !== lead).map(([key, value]) => `${key}: ${plain(value)}`),
  ].join('\n')
}

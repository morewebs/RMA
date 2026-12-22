// Which state the companion shows for what a chat is doing. Pure.

import { canonical } from '../status-words.js'
import { STATES } from './states.js'

/** How long the finished moment lasts before the companion goes back to idle. */
export const FINISHED_MS = 5200

const SEARCH_STEPS = new Set(['web_search', 'web_fetch', 'websearch', 'webfetch', 'search'])

/**
 * First match wins. `chat` is { status }, `attention` the waiting request
 * ({ kind }), `step` the step under way: { tool } while a tool runs, null when a
 * prompt has been sent and no tool has started, undefined when unknown.
 */
export function companionState({ chat = null, attention = null, finishedAt = null, limited = false, step, override = null, now = Date.now() } = {}) {
  if (override && STATES[override]) return override
  if (attention?.kind === 'question') return 'question'
  if (attention) return 'approval'
  const status = canonical(chat?.status)
  if (status === 'failed') return 'failed'
  if (limited) return 'limited'
  if (finishedAt != null && now - finishedAt < FINISHED_MS && now >= finishedAt) return 'finished'
  if (status === 'starting') return 'thinking'
  if (status === 'working') {
    if (step === null) return 'thinking'
    if (step && SEARCH_STEPS.has(String(step.tool ?? '').toLowerCase())) return 'searching'
    return 'running'
  }
  return 'idle'
}

/** The focused chat, else the first row, else nothing (idle). */
export function focusState(rows, focusId, now = Date.now()) {
  const row = rows?.find((r) => r.id === focusId) ?? rows?.[0]
  if (!row) return 'idle'
  return companionState({ ...row, chat: row.chat ?? row, now })
}

// The request at the Studio door. Pure.

import { isCommandRun } from '../../command-card.js'

/** Clicks in the first moments after a request's card appears are ignored. */
export const GUARD_MS = 600

/** Remembers when each request was first shown; a new id starts its own guard. */
export function createGuard(clock = () => Date.now()) {
  let id = null
  let shownAt = 0
  return {
    show(next) {
      if (next === id) return
      id = next
      shownAt = clock()
    },
    open: (current) => current === id && clock() - shownAt >= GUARD_MS,
  }
}

/** The pending request a chat waits on, from its decisions list. */
export function pendingDecision(decisions, id = null) {
  const pending = (decisions ?? []).filter((d) => d.state === 'pending')
  return pending.find((d) => d.id === id) ?? pending.sort((a, b) => (a.created_at ?? 0) - (b.created_at ?? 0))[0] ?? null
}

/** What the card says is being asked, whole: the command, else the input, else the tool. */
export function requestText(decision) {
  const input = decision?.harness_request?.input
  if (isCommandRun(input)) return input.command
  if (typeof input === 'string' && input) return input
  if (input && typeof input === 'object') return JSON.stringify(input, null, 2)
  return decision?.harness_request?.tool_name ?? decision?.tool_name ?? ''
}

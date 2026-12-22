// The request at the Studio door. Pure.

import { isCommandRun } from '../../command-card.js'
import { offeredOptions } from '../attention/roles.js'
import { secretTarget } from '../attention/secret.js'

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

/** What was loaded, only if it was loaded for this very request. */
export const loadedFor = (loaded, chat, request) => (loaded.chat === chat && loaded.request === request ? loaded : null)

/** The pending request a chat waits on, from its decisions list. */
export function pendingDecision(decisions, id = null) {
  const pending = (decisions ?? []).filter((d) => d.state === 'pending')
  return pending.find((d) => d.id === id) ?? pending.sort((a, b) => (a.created_at ?? 0) - (b.created_at ?? 0))[0] ?? null
}

/** The App's own choices with its yes last, on the right: Deny, Always, Allow. */
export const choiceOrder = (options) => [...(options ?? [])].reverse()

/**
 * The buttons the door may offer. It is a quick card, so a request that reads
 * what looks like a secret can only be refused here; its chat can allow it.
 */
export function doorChoices(decision) {
  const request = decision?.harness_request ?? null
  const secret = secretTarget(request?.tool_name ?? decision?.tool_name, request?.input, request)
  return { secret, options: choiceOrder(offeredOptions(decision?.options ?? [], { request, secret, away: true })) }
}

/** What the card says is being asked, whole: the command, else the input, else the tool. */
export function requestText(decision) {
  const request = decision?.harness_request
  const input = request?.input ?? (isCommandRun(request) ? request : undefined)
  if (isCommandRun(input)) return input.command
  if (typeof input === 'string' && input) return input
  if (input && typeof input === 'object') return JSON.stringify(input, null, 2)
  return decision?.harness_request?.tool_name ?? decision?.tool_name ?? ''
}

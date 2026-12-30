// Settings > Context: what RMA adds to the chats on this computer. The daemon
// keeps the choices and says what the defaults are (`/agent-context`); nothing
// here knows a default of its own. No React, so the order in which answers
// arrive is tested directly.

import { errorCopy } from './error-copy.js'

export const CONTEXT_KEYS = ['tab_notes', 'plugin_instructions', 'add_servers']

const choices = (said) =>
  said && CONTEXT_KEYS.every((key) => typeof said[key] === 'boolean')
    ? Object.fromEntries(CONTEXT_KEYS.map((key) => [key, said[key]]))
    : null

/** The daemon's answer, or null when it is not one: then nothing is offered. */
export function readContext(answer) {
  const current = choices(answer?.current)
  const defaults = choices(answer?.defaults)
  return current && defaults ? { current, defaults } : null
}

/**
 * The choices as one page shows them. `state` is `loading`, `ready`, `absent`
 * (a daemon from before these choices) or `failed`; `saving` names the choice
 * on its way, or `reset`. A refused change leaves what the daemon last
 * confirmed. After `close()` no late answer says anything.
 */
export function contextStore(api, onChange) {
  let now = { state: 'loading', current: null, defaults: null, saving: null, error: null }
  let open = true
  // Moves with each request, so an older answer never lands over a newer one.
  let turn = 0
  const set = (change) => {
    now = { ...now, ...change }
    onChange(now)
  }
  const ask = async (request, landed, refused) => {
    const mine = ++turn
    let change
    try {
      change = landed(readContext(await request()))
    } catch (err) {
      change = refused(err)
    }
    if (open && mine === turn) set(change)
  }
  const save = (what, wanted) => {
    if (now.state !== 'ready' || now.saving) return undefined
    set({ saving: what, error: null })
    const failed = (text) => ({ saving: null, error: text || 'That could not be saved. Try again.' })
    return ask(
      () => api.setAgentContext(wanted),
      (said) => (said ? { ...said, saving: null } : failed()),
      (err) => failed(errorCopy(err)),
    )
  }
  return {
    get: () => now,
    load() {
      set({ state: 'loading', error: null })
      return ask(
        () => api.agentContext(),
        (said) => (said ? { state: 'ready', ...said } : { state: 'absent' }),
        (err) => (err?.status === 404 ? { state: 'absent' } : { state: 'failed', error: errorCopy(err) }),
      )
    },
    choose: (key, on) => save(key, { ...now.current, [key]: on }),
    reset: () => save('reset', now.defaults),
    close() {
      open = false
    },
  }
}

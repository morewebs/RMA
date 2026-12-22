// The first run past connecting: who sees it, where a half finished one picks
// up, and the practice request. Pure, over the storage it is handed.

import { N_ } from './i18n/index.js'

export const DONE_KEY = 'openremote-onboarded'
export const STEP_KEY = 'openremote-onboarding-step'
export const OFFERED_KEY = 'openremote-onboarding-resume-offered'
export const NAME_KEY = 'openremote-user-name'
export const MAX_NAME = 60

// Signs that this computer ran RMA before, for a profile with no record of a
// finished first run.
const TRACES = ['openremote-whats-new-seen', 'openremote-check-updates', 'openremote-update-prefs']
const RESUMABLE = ['welcome', 'agents', 'practice', 'ready']

/**
 * 'done': finished. 'mark-done': skip it for good, without a word. 'resume':
 * offer a half finished one, once, at `step`. 'show': a first run.
 */
export function decideFirstRun(get) {
  if (get(DONE_KEY) === '1') return { action: 'done' }
  const step = get(STEP_KEY)
  if (RESUMABLE.includes(step)) {
    return get(OFFERED_KEY) === '1' ? { action: 'mark-done' } : { action: 'resume', step }
  }
  return TRACES.some((key) => get(key) != null) ? { action: 'mark-done' } : { action: 'show' }
}

export const cleanName = (value) => [...String(value ?? '').replace(/\s+/g, ' ').trim()].slice(0, MAX_NAME).join('')

/** The practice waits while a real request does. */
export const canShowPractice = ({ waiting }) => !waiting

export const PRACTICE_ITEM = Object.freeze({
  id: 'practice',
  pending: true,
  toolName: 'Bash',
  input: Object.freeze({ command: 'echo "Hello from RMA"' }),
  options: Object.freeze([
    Object.freeze({ id: 'allow', label: 'Allow' }),
    Object.freeze({ id: 'deny', label: 'Deny' }),
  ]),
})

export const practiceReply = (choice) =>
  choice === 'allow'
    ? N_("That's it. In a real chat, the command runs now.")
    : N_('Good call. Nothing ran.')

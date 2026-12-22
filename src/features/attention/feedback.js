// The short sounds that answer what the person just did. A request, a finish
// or a failure is notify()'s to play.

import { cueForEvent } from '../sounds/cues.js'
import { optionRole } from './roles.js'

// questionResponse() in chat-question.js writes a skipped form this way.
const SKIPPED = /"skip":true\}$/

/** `allowed`, `answered` or `denied` for what was sent back. */
export function answerEvent(choice, request = null) {
  if (choice && typeof choice === 'object') return choice.kind === 'skip' ? 'denied' : 'answered'
  if (typeof choice === 'string' && choice.startsWith('\u0000') && SKIPPED.test(choice)) return 'denied'
  const role = optionRole({ id: choice }, request)
  if (role === 'deny' || choice === 'cancel') return 'denied'
  return role === 'other' ? 'answered' : 'allowed'
}

export const answerCue = (choice, request) => cueForEvent(answerEvent(choice, request))

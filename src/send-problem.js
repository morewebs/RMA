// What the message box says when something did not go through. The words are
// for the person who wrote the message: what happened to it, never which part
// of RMA said so. Pure: tested without a DOM.

import { STILL_WORKING, UNREACHABLE } from './error-copy.js'

const NO_ANSWER = /failed to fetch|fetch failed|network ?error|load failed|err_connection|did not answer in time|got no answer/i

const sentence = (words) => {
  const said = words.trim()
  if (!said) return ''
  const first = said[0].toUpperCase() + said.slice(1)
  return /[.!?…]$/.test(first) ? first : `${first}.`
}

/// The same words without the names of RMA's parts, and without the frame
/// error-copy.js puts around somebody else's sentence.
export function plainWords(text) {
  const line = String(text ?? '').trim()
  if (line.startsWith(UNREACHABLE)) return 'RMA is not responding.'
  if (/^The live stream to the daemon dropped/.test(line)) return 'Connection lost. RMA is reconnecting.'
  if (/^The daemon answered \d+ and gave no reason/.test(line)) return 'That did not work, and RMA gave no reason.'
  // The daemon names the chat by its id, which means nothing to a person.
  if (/^session [0-9a-f-]{36} is not running\.?$/i.test(line)) return 'The App in this chat is not running.'
  const said = line
    .replace(/^The (?:daemon refused|console could not do) this: /, '')
    .replace(/^\u201c(.*)\u201d\.?$/s, '$1')
    .replace(/\b(?:the|its|your) (?:daemon|console)\b/gi, 'RMA')
    .replace(/\b(?:daemon|console)\b/gi, 'RMA')
  return sentence(said)
}

const status = (err) => (typeof err?.status === 'number' ? err.status : null)
const words = (err) => (typeof err === 'string' ? err : typeof err?.message === 'string' ? err.message.trim() : '')
const unanswered = (err) => status(err) === 0 || err?.code === 'timeout' || (status(err) == null && NO_ANSWER.test(words(err)))

/// Whether sending the same message again can end differently. What RMA itself
/// will not send (a picture the App cannot read, a command it has not got)
/// needs a changed message, not another try.
/// `again` marks a stop that has passed by the next try.
export const canTryAgain = (err) => err?.again === true || status(err) != null || err?.code === STILL_WORKING || unanswered(err)

/// The line over the message after a send failed.
export function sendProblem(err) {
  if (err?.code === STILL_WORKING) return 'RMA is still sending this message.'
  if (unanswered(err)) return 'RMA did not answer, so this message may not have been sent.'
  const said = words(err)
  if (status(err) != null) {
    return said && !/^(?:SSE )?HTTP \d+$/.test(said)
      ? `Not sent. ${plainWords(said)}`
      : 'This message was not sent.'
  }
  return said ? plainWords(said) : 'This message was not sent.'
}

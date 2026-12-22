// What one chat is doing, read from the transcript the console already holds:
// its activity, the running step, the last steps, the last line it said, and
// why it stopped. Pure.

import { N_, t } from '../../i18n/index.js'
import { canonical } from '../../status-words.js'
import { stepLine } from '../../step-words.js'
import { clipGraphemes, toOneLine } from './one-line.js'

export const STEPS_KEPT = 20
export const PROMPT_STEP_MAX = 60

/** A prompt as a step: the person's words, without what the App wrapped them in. */
export function promptStep(text) {
  if (typeof text !== 'string') return ''
  let words = text
  if (words.includes('<task-notification>')) {
    words = /<summary>([\s\S]*?)<\/summary>/.exec(words)?.[1] ?? ''
  } else {
    const command = /<command-name>([\s\S]*?)<\/command-name>/.exec(words)
    words = command ? command[1] : words
      .replace(/<(system-reminder|local-command-[\w-]+)>[\s\S]*?<\/\1>/g, ' ')
      .replace(/<[^>]*>/g, ' ')
  }
  return clipGraphemes(words.replace(/\s+/g, ' ').trim(), PROMPT_STEP_MAX)
}

const FAILURES = {
  rate_limit: N_('The usage limit was reached.'),
  overloaded: N_('The service is overloaded.'),
  authentication_failed: N_('Sign-in failed.'),
  oauth_org_not_allowed: N_('Sign-in failed.'),
  billing_error: N_('There is a billing problem on the account.'),
  server_error: N_('The service had an error.'),
  max_output_tokens: N_('The reply hit its length limit.'),
  model_not_found: N_('The model was not found.'),
}

/** One line for a failed turn: the App's own words first, else one per error type. */
export function failureSentence(payload) {
  for (const value of [payload?.error_message, payload?.error_details, payload?.message, payload?.error?.message]) {
    const line = toOneLine(value)
    if (line) return line
  }
  const type = payload?.error_type
  return t(Object.hasOwn(FAILURES, type ?? '') ? FAILURES[type] : 'No detail available.')
}

const LIMIT = /rate.?limit|limite d|usage limit|usage_limit_exceeded|too many requests|api_error_status\W*429|api error:?\s*429/i

// "resets 3pm", "resets at 15:30": the next time the clock reads that.
function resetClock(text, now) {
  const match = /resets?(?:\s+at)?\s+(\d{1,2})(?::(\d{2}))?\s*(am|pm)?\b/i.exec(text)
  if (!match || (!match[2] && !match[3])) return null
  let hour = Number(match[1])
  const half = match[3]?.toLowerCase()
  if (half) hour = (hour % 12) + (half === 'pm' ? 12 : 0)
  if (hour > 23 || Number(match[2] ?? 0) > 59) return null
  const at = new Date(now)
  at.setHours(hour, Number(match[2] ?? 0), 0, 0)
  if (at.getTime() <= now) at.setDate(at.getDate() + 1)
  return at.getTime()
}

/** `{ resetsAt }` when the words say a usage limit stopped the App, else null. */
export function limitFrom(text, now = Date.now()) {
  if (typeof text !== 'string' || !LIMIT.test(text)) return null
  const epoch = /\|\s*(\d{10})\b/.exec(text)
  return { resetsAt: epoch ? Number(epoch[1]) * 1000 : resetClock(text, now) }
}

// What Claude Code answers with, as its own reply, when a limit ends a turn.
const LIMIT_REPLY = /^(claude( ai)? usage limit reached|you['\u2019]ve hit your [\w\s-]*limit)/i

/**
 * Whether a loaded transcript has caught up with the chat list. A stream that
 * closed keeps its old timeline, which says nothing about now.
 */
export function recordIsCurrent(session, chat) {
  if (!Array.isArray(chat?.timeline)) return false
  return Number.isSafeInteger(session?.attention_head) && Number.isSafeInteger(chat.foldedSeq)
    // The list's head is the next sequence number, one past the last event.
    ? chat.foldedSeq + 1 >= session.attention_head
    : (chat.foldedAt ?? 0) > (session?.updated_at ?? 0)
}

const toolStep = (item) => stepLine({ name: item.name, input: item.input }, item.result == null)

/**
 * One chat's live facts. `activity` refines the daemon's status and never
 * replaces it: thinking and working are both a running turn, question and
 * approval are both waiting.
 */
export function liveFacts(timeline, status, { now = Date.now(), error = '' } = {}) {
  const items = timeline ?? []
  const word = canonical(status)
  const steps = []
  let seq = 0
  const add = (text, id = null) => {
    if (!text) return
    seq += 1
    steps.push(id ? { seq, text, id } : { seq, text })
    if (steps.length > STEPS_KEPT) steps.shift()
  }
  let prompted = false
  let tool = null
  let said = ''
  let ended = null
  let waiting = null
  for (const item of items) {
    if (item.kind === 'message' && item.role === 'user') {
      prompted = true
      tool = null
      said = ''
      ended = null
      add(promptStep(item.text))
    } else if (item.kind === 'tool') {
      tool = item
      said = ''
      ended = null
      add(toolStep(item), item.id)
      if (item.state === 'failed') add(t('A step failed'))
    } else if (item.kind === 'message' && item.role === 'agent') {
      said = item.text ?? ''
    } else if (item.turnEnd) {
      ended = item
    } else if (item.kind === 'decision' && item.pending && !waiting) {
      waiting = item.decisionKind === 'question' ? 'question' : 'approval'
    }
  }

  const busy = word === 'starting' || word === 'working' || word === 'waiting'
  const reason = (ended?.turnEnd === 'failed' ? ended.reason : null) ?? (word === 'failed' ? error ?? '' : '')
  const limit = busy ? null : limitFrom(reason, now) ?? (LIMIT_REPLY.test(said) ? limitFrom(said, now) : null)
  const failed = !busy && !limit && (word === 'failed' || ended?.turnEnd === 'failed')
  const running = tool && tool.result == null ? tool : null

  let activity = 'idle'
  if (waiting || word === 'waiting') activity = waiting ?? 'approval'
  else if (busy) activity = tool ? 'working' : 'thinking'
  else if (limit) activity = 'limited'
  else if (failed) activity = 'failed'
  else if (word === 'idle' && prompted && !ended && said) activity = 'finished'

  const last = busy || ended ? '' : toOneLine(said)
  add(last)
  return {
    activity,
    // The last tool stays on the line after it returns, until the next event.
    tool: busy ? running ?? tool : null,
    running: Boolean(running),
    steps,
    lastLine: last,
    limit,
    failure: failed ? toOneLine(reason) || failureSentence(null) : '',
  }
}

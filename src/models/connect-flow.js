// Connecting, as steps a person can follow. The daemon runs the check; this
// file turns its answer into five rows that never change number or order, so
// nothing on screen moves while they advance.

import { failureCopy } from './connections.js'

export const POLL_MS = 400

const STEPS = [
  { id: 'reach', pending: 'Reach the server', running: 'Reaching the server…', ok: 'Server reached', failed: 'Server not reached' },
  { id: 'key', pending: 'Check the key', running: 'Checking the key…', ok: 'Key accepted', failed: 'Key refused' },
  { id: 'models', pending: 'Find its models', running: 'Finding its models…', ok: 'Models found', failed: 'No models found' },
  { id: 'reply', pending: 'Get a reply', running: 'Waiting for a short reply…', ok: 'Reply works', failed: 'No reply' },
  { id: 'tools', pending: 'Try a tool', running: 'Trying a tool…', ok: 'Tools work', failed: "Tools don't work" },
]
const STATES = new Set(['pending', 'running', 'ok', 'failed', 'skipped'])

/** All five rows, whatever subset or order the answer carried. */
export function stepRows(answer = null) {
  const sent = new Map((answer?.steps ?? []).map((step) => [step.id, step]))
  // A step skipped after a failure was not reached; one skipped on the way to
  // a pass (a voice server has no reply to give) was not needed.
  const stopped = [...sent.values()].some((step) => step.state === 'failed')
  return STEPS.map((step) => {
    const got = sent.get(step.id)
    const state = STATES.has(got?.state) ? got.state : 'pending'
    return {
      id: step.id,
      state,
      label: state === 'skipped' ? step.pending : step[state],
      note: state === 'skipped' ? (stopped ? 'Not checked' : 'Not needed') : null,
      message: got?.message ?? null,
    }
  })
}

/** What a screen reader hears: the step at work, then the outcome once. */
export function stepAnnouncement(answer) {
  const rows = stepRows(answer)
  const failed = rows.find((row) => row.state === 'failed')
  if (answer?.done) return failed ? failed.label : 'All checks passed'
  return rows.find((row) => row.state === 'running')?.label ?? ''
}

export function failedStep(answer) {
  return stepRows(answer).find((row) => row.state === 'failed') ?? null
}

/** The first chat model that was tested, else the first one listed. */
export function testedModel(draft) {
  const chat = (draft?.models ?? []).filter((model) => (model.type ?? 'chat') === 'chat')
  return chat.find((model) => model.tested) ?? chat[0] ?? null
}

/**
 * What a finished check lets the person do. `save` is null when there is
 * nothing worth keeping, 'connect' after a pass, 'later' when a failed one can
 * be kept without being offered in pickers. `useAnyway` is offered only once
 * the server has listed models, because without one there is nothing to use.
 */
export function checkOutcome(answer, { name = null, model = null } = {}) {
  if (!answer?.done) return null
  const draft = answer.draft ?? null
  const step = failedStep(answer)
  if (!step) {
    return draft
      ? { ok: true, failure: null, save: 'connect', useAnyway: false }
      : {
          ok: false,
          failure: { title: 'The check ended without a result.', detail: null, action: 'retry' },
          save: null,
          useAnyway: false,
        }
  }
  return {
    ok: false,
    failure: failureCopy({
      step: step.id,
      name: name || 'This server',
      model: model || testedModel(draft)?.name || testedModel(draft)?.id,
      message: step.message,
      kind: draft?.kind,
      hasKey: draft?.has_key !== false,
    }),
    save: draft ? 'later' : null,
    useAnyway: Boolean(draft?.models?.length) && (step.id === 'reply' || step.id === 'tools'),
  }
}

// What was pasted, without the quotes and spaces around it.
const typedAddress = (value) => String(value ?? '').trim().replace(/^["'`<\s]+|["'`>\s]+$/g, '')

/** The server part of whatever was typed: no scheme, path or slashes. */
const typedHost = (value) => typedAddress(value).replace(/^https?:[\\/]*/i, '').split(/[\\/?#]/)[0]

/**
 * The two things RMA cannot put right itself, or null. Everything else goes to
 * the machine as typed: it cleans slashes, a missing scheme, /v1 and a full
 * request path, and tries the likely forms.
 */
export function addressProblem(value) {
  const scheme = typedAddress(value).match(/^([a-z][a-z0-9+.-]*):\/\//i)?.[1]?.toLowerCase()
  if (scheme && scheme !== 'http' && scheme !== 'https') return 'Use an http or https address.'
  if (typedHost(value).includes('@')) return 'Put the key in the Key field, not in the address.'
  return null
}

/** A first name for a new server: what the daemon read, or where it is. */
export function suggestedName(draft, address) {
  return String(draft?.name ?? '').trim() || typedHost(address).toLowerCase() || 'My server'
}

/** That name, or the first free one after it: the machine refuses a second of the same. */
export function freeName(name, connections) {
  const taken = new Set((connections ?? []).map((entry) => String(entry.name).toLowerCase()))
  let free = name
  for (let n = 2; taken.has(free.toLowerCase()); n += 1) free = `${name} ${n}`
  return free
}

/** Follow one check until it is done. `onBeat` sees every answer, the last too. */
export async function followCheck(read, onBeat, { signal, wait = pause } = {}) {
  let misses = 0
  for (;;) {
    if (signal?.aborted) return null
    let answer
    try {
      answer = await read()
      misses = 0
    } catch (err) {
      if (signal?.aborted) return null
      // One dropped poll is not a failed check. A refusal is an answer.
      misses += 1
      if (err?.status > 0 || misses >= 3) throw err
      await wait(POLL_MS, signal)
      continue
    }
    if (signal?.aborted) return null
    onBeat(answer)
    if (answer?.done) return answer
    await wait(POLL_MS, signal)
  }
}

function pause(ms, signal) {
  return new Promise((resolve) => {
    const finish = () => {
      clearTimeout(timer)
      signal?.removeEventListener('abort', finish)
      resolve()
    }
    const timer = setTimeout(finish, ms)
    signal?.addEventListener('abort', finish, { once: true })
  })
}

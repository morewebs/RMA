// Race: one prompt into two to four harnesses at once, each chat in its own
// pane, so the answers sit side by side and the comparison is a look rather
// than six manual chats. The rules live here - which harnesses can be offered,
// what is refused and why, how the Apps start together and what a retry may
// do, and the layout plan - so the modal only renders them and they can be
// tested without a browser or a daemon.
//
// The layout is built from split.js's own splitLeaf and balanceSplit: this is a
// plan about what to call, not a second split implementation.

import { MAX_PANES, balanceSplit, leaves, paneCount, splitLeaf } from './split.js'
import { pickable } from './harness-manager.js'
import { harnessName } from './harness-names.js'

/// A race compares at least two answers; one chat is just a chat.
export const RACE_MIN = 2

/// The window's pane cap is the race's own ceiling: a fifth pane cannot be
/// shown, so a fifth harness cannot race.
export const RACE_MAX = MAX_PANES

/// The harnesses a race can offer: installed on this machine and not turned
/// off, which is the same rule every picker in the console uses (`pickable`),
/// so "installed" cannot mean two things in two places.
export function offerableHarnesses(harnesses) {
  return (harnesses ?? [])
    .filter(pickable)
    .map((harness) => ({ id: harness.id, name: harnessName(harness.id) }))
}

/// How many panes this window could still open for a race.
///
/// An empty pane (the primary before anything is open in it) is a pane the race
/// can fill rather than one that is in the way, so it counts as a free slot:
/// a two-chat race on a fresh window is one pane filled and one opened, not two
/// panes opened beside a blank.
export function freePanes(layout) {
  const focused = leaves(layout.root).find((leaf) => leaf.id === layout.focus)
  const reusable = focused && focused.view === null ? 1 : 0
  return Math.max(0, MAX_PANES - paneCount(layout) + reusable)
}

/// Whether the modal may start, and the sentence that says why not.
///
/// `chosen` is the harness ids the person switched on, in the order they did
/// it. A refusal never half-starts: the modal asks for exactly what is wrong
/// before any chat is created, and `missing` names the harnesses that would not
/// fit so the sentence can be specific rather than a count.
export function racePlan({ offerable, chosen, free, prompt }) {
  const offered = offerableHarnesses(offerable)
  const picked = (chosen ?? []).filter((id) => offered.some((h) => h.id === id))
  const base = { offerable: offered, chosen: picked, count: picked.length }
  if (offered.length < RACE_MIN) {
    return { ...base, canStart: false, refusal: { code: 'no-harnesses' } }
  }
  if (picked.length < RACE_MIN) {
    return { ...base, canStart: false, refusal: { code: 'too-few' } }
  }
  if (picked.length > RACE_MAX) {
    return { ...base, canStart: false, refusal: { code: 'too-many' } }
  }
  if (free < RACE_MIN) {
    return { ...base, canStart: false, refusal: { code: 'no-panes' } }
  }
  if (picked.length > free) {
    const nameOf = (id) => offered.find((h) => h.id === id)?.name ?? id
    return {
      ...base,
      canStart: false,
      refusal: {
        code: 'not-enough-panes',
        free,
        missing: picked.slice(free).map(nameOf),
      },
    }
  }
  if (String(prompt ?? '').trim() === '') {
    return { ...base, canStart: false, refusal: { code: 'no-prompt' } }
  }
  return { ...base, canStart: true, refusal: null }
}

/// The create calls, one per harness, each with the same trimmed prompt. The
/// prompt is not repeated per harness by accident: it is the whole point.
export function racePrompts(harnesses, prompt) {
  const text = String(prompt ?? '').trim()
  return (harnesses ?? []).map((harness) => ({ harness, text }))
}

/// One App's place in a race, in the order the Apps were picked.
///
/// `state` is where its start stands: `waiting` has not begun, `creating`
/// waits on its chat (the slow part: the App boots), `sending` has a chat and
/// is handing it the prompt, `started` is done, `failed` stopped at one of the
/// two steps, and `cancelled` was called off while its chat booted. `id` is
/// the chat once it exists. `createRequest` and `promptRequest` are the request
/// ids of a step whose outcome is unknown (its answer never came back), so a
/// retry asks the daemon about that same request instead of starting a second
/// chat or saying the prompt twice; a step the daemon refused keeps none, and
/// its retry is a new request.
export function racersFor(harnesses) {
  return (harnesses ?? []).map((harness) => ({
    harness,
    state: 'waiting',
    id: null,
    createRequest: null,
    promptRequest: null,
    message: null,
  }))
}

const BUSY = new Set(['creating', 'sending'])

/// Whether a racer is still on its way: its chat booting, or its prompt out.
export function racerBusy(racer) {
  return BUSY.has(racer?.state)
}

/// Start one App: its chat, then the prompt. Resolves with the App's new place
/// in the race and never rejects, so a race waits on every App at once and
/// reads each outcome on its own. A racer that already has a chat (its prompt
/// is what failed) gets the prompt alone.
///
/// `create(harness, requestId)` resolves with the chat id; `prompt(id, text,
/// requestId)` sends the prompt; both throw an error carrying `requestId` when
/// their outcome is unknown. `cancelled()` is asked when a chat comes up: a
/// race called off while it booted hands it to `discard(id)` (it never had
/// the prompt) instead. `onRacer` hears every step; `describe(err)` is the
/// sentence a failure shows.
export async function startRacer(racer, text, {
  create,
  prompt,
  cancelled = () => false,
  discard = async () => {},
  onRacer = () => {},
  describe = (err) => String(err?.message ?? err),
} = {}) {
  let current = { ...racer, message: null }
  const move = (next) => {
    current = next
    onRacer(current)
    return current
  }
  if (current.id == null) {
    move({ ...current, state: 'creating' })
    let id
    try {
      id = await create(current.harness, current.createRequest)
    } catch (err) {
      return move({ ...current, state: 'failed', message: describe(err), createRequest: err?.requestId ?? null })
    }
    if (cancelled()) {
      try {
        await discard(id)
      } catch {
        // The chat stays in the list, stopped or not; nothing here can say so.
      }
      return move({ ...current, state: 'cancelled', createRequest: null })
    }
    current = { ...current, id, createRequest: null }
  }
  move({ ...current, state: 'sending' })
  try {
    await prompt(current.id, text, current.promptRequest)
  } catch (err) {
    return move({ ...current, state: 'failed', message: describe(err), promptRequest: err?.requestId ?? null })
  }
  return move({ ...current, state: 'started', promptRequest: null })
}

/// Start every App at once, so one slow boot holds up no other and the
/// answers really are side by side. Resolves when every App has settled, with
/// the racers in the order they were picked.
export async function runRace(racers, text, deps) {
  const settled = await Promise.allSettled((racers ?? []).map((racer) => startRacer(racer, text, deps)))
  return settled.map((result, i) =>
    result.status === 'fulfilled'
      ? result.value
      : { ...racers[i], state: 'failed', message: String(result.reason?.message ?? result.reason) },
  )
}

/// The create a racer leaves behind when the race is left: one that failed
/// with its outcome unknown (its request id kept), whose chat may still come
/// up after the dialog is gone. Null for every other racer.
export function lateCreate(racer) {
  return racer?.state === 'failed' && racer.id == null && racer.createRequest ? racer.createRequest : null
}

/// Ask a little longer what became of a create whose answer never came back,
/// and hand a chat that did come up to `discard(id)`: it never had the
/// prompt, so it is put away like one that came up after Cancel rather than
/// left empty in the list. A receipt that cannot be read, that the daemon has
/// no record of, or that says the create failed ends the ask: no chat came
/// up. Never rejects.
export async function putAwayLateChat(requestId, {
  receipt,
  discard = async () => {},
  sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms)),
  tries = 3,
  delayMs = 2000,
} = {}) {
  if (!requestId || typeof receipt !== 'function') return
  for (let attempt = 0; attempt < tries; attempt += 1) {
    if (attempt > 0) await sleep(delayMs)
    let answer
    try {
      answer = await receipt(requestId)
    } catch {
      return
    }
    if (answer?.status === 'completed') {
      const id = answer.result?.id
      if (!id) return
      try {
        await discard(id)
      } catch {
        // The chat stays in the list, stopped or not; nothing here can say so.
      }
      return
    }
    if (answer?.status !== 'accepted') return
  }
}

/// Whether a racer can be tried again now. Only a failure is retried; one
/// with a chat already has its pane and needs only the prompt, and one without
/// needs a pane of its own.
export function retryable(racer, { free = 0 } = {}) {
  if (racer?.state !== 'failed') return false
  return racer.id != null || free >= 1
}

/// What the line under the Apps says about a race in progress or done, and
/// the failures it lists with their reasons. It never points at Start: once
/// any chat is up, a race goes on through the retry on each App's own row.
export function raceSummary(racers, { free = 0, nameOf = (harness) => harness } = {}) {
  const list = racers ?? []
  const total = list.length
  const busy = list.some(racerBusy)
  const opened = list.filter((racer) => racer.id != null && racer.state !== 'cancelled').length
  const started = list.filter((racer) => racer.state === 'started').length
  const failed = list.filter((racer) => racer.state === 'failed')
  const failures = failed.map((racer) => ({
    harness: racer.harness,
    name: nameOf(racer.harness),
    reason: racer.message ?? '',
  }))
  if (busy) {
    return { busy, failures, text: `${started} of ${total} started. Cancel stops the ones still starting.` }
  }
  if (failed.length === 0) return { busy, failures, text: '' }
  const head = started === 0 ? `None of the ${total} started.` : `${started} of ${total} started.`
  const behind = opened === 0 ? '' : opened === 1 ? ' Its chat is open behind this dialog.' : ' Their chats are open behind this dialog.'
  const stuck = failed.some((racer) => !retryable(racer, { free })) ? ' Close a pane to retry.' : ''
  return { busy, failures, text: `${head}${behind}${stuck}` }
}

/// The folder a race starts in: the one the chat in focus runs in, when that
/// chat runs on this computer. A folder on another computer is not a folder
/// here, so a chat that runs elsewhere leaves the race in the home folder, and
/// `elsewhere` lets the dialog say why.
export function raceWorkspace(record, thisDevice) {
  if (!record) return { workspace: null, elsewhere: false }
  if (record.executor && record.executor !== thisDevice) return { workspace: null, elsewhere: true }
  return { workspace: record.workspace ?? null, elsewhere: false }
}

/// The deepest split that holds every race pane, so the plan can even out the
/// race's own row without touching the sizes of panes that were already there.
function deepestSplitHolding(node, views) {
  if (!node || node.type !== 'split') return null
  const seen = new Set(leaves(node).map((leaf) => leaf.view))
  if (!views.every((view) => seen.has(view))) return null
  for (const child of node.children) {
    const deeper = deepestSplitHolding(child, views)
    if (deeper) return deeper
  }
  return node
}

/// The window after the race.
///
/// Returns the layout to set and `primary`: the chat the caller must navigate
/// the primary pane to, or null. An empty focused pane *is* the primary pane,
/// and its view is the console's navigation rather than a leaf field
/// (`setLeafView` refuses to write into an empty leaf for exactly that reason),
/// so the race hands that chat back instead of trying to fill the pane itself.
///
/// Every other chat opens as a new pane to the right of the last one, in the
/// order they were chosen, and the race's own row is evened out so the answers
/// are the same size on screen. At the pane cap the layout comes back untouched:
/// the caller refused before it got here, and half a race is worse than none.
export function raceLayout(layout, views) {
  const ids = (views ?? []).filter(Boolean)
  if (ids.length === 0) return { primary: null, layout }
  const focused = leaves(layout.root).find((leaf) => leaf.id === layout.focus)
  const primary = focused && focused.view === null ? ids[0] : null
  const seats = primary ? ids.slice(1) : ids
  let next = layout
  for (const id of seats) {
    const after = splitLeaf(next, next.focus, 'row', id)
    if (after === next) return { primary: null, layout }
    next = after
  }
  const row = seats.length > 0 ? deepestSplitHolding(next.root, seats) : null
  return { primary, layout: row ? balanceSplit(next, row.id) : next }
}

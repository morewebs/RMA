// Stopping a team from the console: a chat and everything under it, on the
// daemon that runs the chat.
//
// Every console stop of more than one chat comes through here: the palette's
// Stop everything and its per-app page, the team bar's Stop all, and the
// archive and delete questions. A team is therefore always stopped the same
// way, in one request to the daemon that runs it, roots first, without the
// stopped workers' reports waking the lead they belong to.
//
// The daemon's answer names each member's outcome. Two kinds of daemon say
// less, and both are met here rather than at every caller:
//
// - One from before that answer stops everything under the chat (and never
//   the chat itself), then answers a bare count. The chat itself is stopped
//   on its own when it was asked for, and then each member this console
//   knew of is asked once more, so one whose stop did not land is stopped
//   now or named rather than guessed at. The count alone cannot vouch for
//   them: it can include a worker the list had not shown yet. When it covers
//   every known member, one that answers "not running" was taken down by
//   the team stop, and counts as stopped.
// - One that does not offer the route to this device at all (the peer gate's
//   refusal, or a route it does not have) gets per-member stops: the chat
//   first, then each level after the one above it, every member answering
//   and none aborting the rest.
//
// A stop that did not answer in time, a device that could not be reached, or
// a refusal from the route itself (a chat the device does not run) is
// neither: nobody knows what stopped, so every member the list shows live is
// a failure that says so, and no second round of stops is sent behind a
// first one that may still be landing.
//
// Pure apart from the client it is handed, so it is tested with a fake.

import { sessionGone } from './api/daemon.js'
import { errorCopy } from './error-copy.js'
import { canonical, isActive } from './status-words.js'
import { descendantsOf, isAlive, nameOf } from './team.js'

export const STOPPED = 'stopped'
export const NOT_RUNNING = 'not_running'
export const FAILED = 'failed'

const OUTCOMES = [STOPPED, NOT_RUNNING, FAILED]

// A route this device does not offer: refused by the peer gate, absent, or
// answering another method. Absent is the daemon's bare 404, with no words
// at all: a refusal from the route itself carries its words (the gate's "no
// such chat here"), and so does a 404 from the way there (a paired phone
// whose access was taken back). Anything else came from the route itself.
function noRoute(err) {
  return err?.status === 403 || err?.status === 405 || (err?.status === 404 && !err?.body && err?.message === 'HTTP 404')
}

// The daemon saying it does not run this chat: its 404, with its words. A
// 404 without them came from the way there, and says nothing of the chat.
function notRunning(err) {
  return sessionGone(err) && Boolean(err?.body)
}

/** Whether a member is down after a stop: stopped by it, or not running to begin with. */
export function isDown(member) {
  return member?.outcome === STOPPED || member?.outcome === NOT_RUNNING
}

/** Whether a session has a process attached, in either status vocabulary. */
export function isLive(session) {
  return isAlive(session) || isActive(session?.status)
}

/** Whether a chat runs on another device than this console's own. */
export function runsElsewhere(executor, thisDevice) {
  return Boolean(executor) && executor !== thisDevice
}

/**
 * The client for the daemon that runs a chat. A chat this computer runs (or
 * a private one, with no executor) is the console's own daemon: aiming it at
 * `/devices/{this device}` would send the request on a trip to itself.
 */
export function chatClient({ api, apiFor, thisDevice = null }, executor) {
  return runsElsewhere(executor, thisDevice) && typeof apiFor === 'function' ? apiFor(executor) : api
}

/**
 * The live members of a chat's tree, level by level: the chat itself first
 * when it is included (asked whatever its listed status, since the list can
 * be a poll behind), then its workers, then theirs.
 */
export function stopLevels(sessions, chatId, { includeSelf = false } = {}) {
  const list = Array.isArray(sessions) ? sessions : []
  const levels = []
  if (includeSelf) levels.push([list.find((s) => s.id === chatId) ?? { id: chatId }])
  const offset = includeSelf ? 0 : 1
  for (const { session, depth } of descendantsOf(list, chatId)) {
    if (!isLive(session)) continue
    const at = depth - offset
    levels[at] = [...(levels[at] ?? []), session]
  }
  return levels.filter((level) => level?.length)
}

function member(session, outcome, reason = null) {
  const row = { id: session.id, title: nameOf(session), outcome }
  return outcome === FAILED ? { ...row, reason: reason || 'It did not say why.' } : row
}

function settled(session, result) {
  if (result.status === 'fulfilled') return member(session, STOPPED)
  const err = result.reason
  if (notRunning(err)) return member(session, NOT_RUNNING)
  // Another stop of the same chat got there first and is landing now.
  if (err?.status === 409 && /already stopping/i.test(String(err?.message ?? ''))) return member(session, STOPPED)
  return member(session, FAILED, errorCopy(err))
}

// A daemon without the team stop route has no process to stop for a worker
// between its session record and its boot, so it answers "not running" for
// one that can still boot and run its brief.
const STILL_STARTING = 'It was still starting, so it could not be stopped yet.'

// Whether a member that answered "not running" may still run. The list the
// caller holds can be a poll behind, so a member it shows starting is asked
// again: one that booted and exited since is down, and one still starting,
// or running by now, is not. A client that cannot be asked, or does not
// answer, leaves the list's word standing.
async function mayStillRun(client, session) {
  if (canonical(session.status) !== 'starting') return false
  if (typeof client?.session !== 'function') return true
  try {
    return isLive(await client.session(session.id))
  } catch (err) {
    return !notRunning(err)
  }
}

/**
 * Stop these members level by level; every member answers, and none aborts
 * the rest. With `vouched`, a team stop has already taken every member down,
 * so one that answers "not running" was stopped by it.
 */
export async function stopEach(client, levels, { vouched = false } = {}) {
  const members = []
  for (const level of levels) {
    const results = await Promise.allSettled(level.map((session) => client.stop(session.id)))
    const rows = await Promise.all(level.map(async (session, i) => {
      const row = settled(session, results[i])
      if (row.outcome !== NOT_RUNNING) return row
      if (vouched) return { ...row, outcome: STOPPED }
      if (await mayStillRun(client, session)) return member(session, FAILED, STILL_STARTING)
      return row
    }))
    members.push(...rows)
  }
  return members
}

function fromDaemon(row, list) {
  const id = String(row?.id ?? '')
  const known = list.find((s) => s.id === id)
  const outcome = OUTCOMES.includes(row?.outcome) ? row.outcome : FAILED
  const title = typeof row?.title === 'string' && row.title.trim() ? row.title.trim() : nameOf(known)
  const out = { id, title, outcome }
  return outcome === FAILED ? { ...out, reason: row?.reason || 'It did not say why.' } : out
}

function result(members, legacy) {
  return { stopped: members.filter((m) => m.outcome === STOPPED).length, members, legacy }
}

/**
 * Stop a chat's team: everything under it, and the chat itself with
 * `includeSelf`. Never throws; resolves `{ stopped, members, legacy }`, one
 * member per chat the stop reached or knew of, each `stopped`,
 * `not_running` or `failed` (with a `reason` a person can read).
 */
export async function stopTree(client, { chatId, sessions = [], includeSelf = false } = {}) {
  const list = Array.isArray(sessions) ? sessions : []
  const levels = stopLevels(list, chatId, { includeSelf })
  let answer
  try {
    answer = await client.stopTree(chatId, { includeSelf })
  } catch (err) {
    if (noRoute(err)) return result(await stopEach(client, levels), true)
    // Unknown: a member the list shows live may still be running. The chat
    // itself is in the levels whatever the list says, so one the list shows
    // down is said as such, and one the list does not know stays unknown.
    const reason = errorCopy(err)
    const unknown = (session) => session.status === undefined || isLive(session)
    return result(
      levels.flat().map((session) => (unknown(session) ? member(session, FAILED, reason) : member(session, NOT_RUNNING))),
      false,
    )
  }
  if (Array.isArray(answer?.members)) return result(answer.members.map((row) => fromDaemon(row, list)), false)
  // A daemon from before the per-member answer: it stopped everything under
  // the chat and left the chat itself up.
  const own = includeSelf ? levels.slice(0, 1) : []
  const below = includeSelf ? levels.slice(1) : levels
  const members = await stopEach(client, own)
  const count = Number(answer?.stopped)
  const covered = Number.isFinite(count) && count >= below.flat().length
  members.push(...(await stopEach(client, below, { vouched: covered })))
  return result(members, true)
}

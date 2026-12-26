// What becomes of a lead's workers when the lead is archived or deleted.
//
// The question (LeadWorkersModal) is asked first, and a team can change
// while it is open: a lead mid-turn keeps starting workers. So every answer
// reads the team as it stands after the answer, never the list the question
// opened on.
//
// "Stop and archive all" and "Delete all" stop the lead with its whole team
// first, in one request (stop-tree.js), so the lead cannot start new workers
// while the rest is taken down, and the stopped workers' reports cannot start
// it again. Only the members that are down after it are then hidden or
// deleted: one the stop left down, or one it never reached that the list
// shows down. Every other member is still running, a worker started while
// the team was stopping included. It stays in the list, where it can be
// seen, and is named with its reason in the question's own slot, which
// stays open until those names are read.
//
// Pure apart from the actions it is handed, so it is tested with fakes.

import { errorCopy } from './error-copy.js'
import { isDown, isLive } from './stop-tree.js'
import { descendantsOf, nameOf } from './team.js'

/** Why a worker the stop never reached stays: the list shows it running. */
export const STARTED_DURING_STOP = 'It was started while the team was stopping, and is still running.'

// The same for the chat the stop started from, which no answer should leave
// out: it was not started meanwhile, so it is not said to have been.
const NOT_REACHED = 'The stop did not reach it, and it is still running.'

/** "1 chat" and "6 chats". */
function chats(n) {
  return n === 1 ? '1 chat' : `${n} chats`
}

function nameFor(id, list, said) {
  const member = said.get(id)
  if (member?.title) return member.title
  const session = list.find((s) => s.id === id)
  return session ? nameOf(session) : 'A chat'
}

function outcomes(outcome) {
  return new Map((outcome?.members ?? []).filter((m) => m?.id).map((m) => [m.id, m]))
}

// Which of these chats are down after the stop, and which stayed, each with
// why. A chat the stop named is what the stop said. One it never named (a
// worker started after the stop read the team) is what the list read after
// it shows: down, or still running. `lead` is the chat the stop started from.
function settle(ids, said, list, lead) {
  const down = new Set()
  const failures = []
  for (const one of ids) {
    const member = said.get(one)
    if (member ? isDown(member) : !isLive(list.find((s) => s.id === one))) {
      down.add(one)
      continue
    }
    const reason = member ? (member.reason ?? null) : one === lead ? NOT_REACHED : STARTED_DURING_STOP
    failures.push({ id: one, name: nameFor(one, list, said), reason })
  }
  return { down, failures }
}

/**
 * The chats an archive answer hides, from the list read after the answer:
 * - 'leave': the chat alone;
 * - 'with': the chat and everyone under it now;
 * - 'stop': the chat and every member that is down after the stop, the
 *   workers it found that the list had not shown yet included. A member
 *   that is still running (the chat itself too) is not hidden, and is named
 *   in `failures`.
 */
export function archivePlan(choice, id, sessions, outcome = null) {
  const list = Array.isArray(sessions) ? sessions : []
  const team = descendantsOf(list, id).map(({ session }) => session.id)
  if (choice === 'leave') return { archive: [id], failures: [] }
  if (choice !== 'stop') return { archive: [id, ...team], failures: [] }
  const said = outcomes(outcome)
  const ids = [...new Set([id, ...team, ...said.keys()])]
  const { down, failures } = settle(ids, said, list, id)
  return { archive: ids.filter((one) => down.has(one)), failures }
}

/** Answer an archive question: stop first when the answer says so, then read the list. */
export async function archiveTeam({ id, choice, sessions, stopTree }) {
  const outcome = choice === 'stop' ? await stopTree(id, { includeSelf: true }) : null
  return archivePlan(choice, id, sessions(), outcome)
}

/**
 * "Delete all": stop the lead with its team, read the list, then delete
 * every member that is down after the stop, each before the one that
 * started it (workers found only by the stop first, being the newest), and
 * the lead last. Resolves `{ gone, failures, leadError }`: the ids deleted,
 * every chat that stayed with its reason, and what to tell the one who
 * asked when the lead itself stayed.
 */
export async function deleteTeam({ id, sessions, stopTree, deleteOne }) {
  const outcome = await stopTree(id, { includeSelf: true })
  const list = sessions()
  const said = outcomes(outcome)
  const tree = descendantsOf(list, id).map(({ session }) => session.id)
  const known = new Set([id, ...tree])
  const found = [...said.keys()].filter((one) => !known.has(one))
  const { down, failures } = settle([id, ...tree, ...found], said, list, id)
  const order = [...found, ...[...tree].reverse()].filter((one) => down.has(one))
  const gone = new Set()
  for (const one of order) {
    try {
      await deleteOne(one)
      gone.add(one)
    } catch (err) {
      failures.push({ id: one, name: nameFor(one, list, said), reason: errorCopy(err) })
    }
  }
  let leadError = null
  if (!down.has(id)) {
    leadError = new Error('This chat did not stop, so it was not deleted')
  } else {
    try {
      await deleteOne(id)
      gone.add(id)
    } catch (err) {
      leadError = err
    }
  }
  return { gone, failures, leadError }
}

/**
 * The question's one row when the work behind an answer threw before it
 * could say what went: the chat itself, and why. Nothing was hidden or
 * deleted by then that the list would not show.
 */
export function teardownFailure(id, sessions, err) {
  const list = Array.isArray(sessions) ? sessions : []
  return [{ id, name: nameFor(id, list, new Map()), reason: errorCopy(err) }]
}

/**
 * The question once answered. A stop or a delete keeps it open while it
 * works, so what did not go can be said in it; any other answer closes it.
 * While it works it cannot be closed (that would hide the outcome); once it
 * has said what did not go, any answer closes it.
 */
export function answeredAsk(ask, choice) {
  if (!ask) return null
  if (ask.phase === 'working') return ask
  if (ask.phase === 'done') return null
  return choice === 'stop' || choice === 'delete' ? { ...ask, phase: 'working', choice } : null
}

/** The workers the question names, and how many more there are. */
export function namedWorkers(team, most = 6) {
  const names = team.map(({ session }) => nameOf(session))
  // Never "and 1 more": its name takes no more room than that.
  return names.length <= most + 1 ? { names, more: 0 } : { names: names.slice(0, most), more: names.length - most }
}

/** The question when its work is done: closed when everything went, else open on what did not. */
export function settledAsk(ask, id, failures) {
  if (!ask || ask.id !== id) return ask
  return failures?.length ? { ...ask, phase: 'done', failures } : null
}

/** The question's slot: what is happening while it works, then what did not go. */
export function teardownLine(ask, count = 0) {
  const archive = ask?.action === 'archive'
  if (ask?.phase === 'working') return archive ? `Stopping ${chats(count)}.` : `Stopping and deleting ${chats(count)}.`
  if (ask?.phase !== 'done') return ''
  const n = ask.failures?.length ?? 0
  if (archive) return `${chats(n)} did not stop, so ${n === 1 ? 'it stays' : 'they stay'} in the list.`
  return `${chats(n)} ${n === 1 ? 'was' : 'were'} not deleted and ${n === 1 ? 'stays' : 'stay'} in the list.`
}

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
// it again. Only the members whose stop left them down are then hidden or
// deleted: a worker that is still running stays in the list, where it can be
// seen, and is named with its reason in the question's own slot, which stays
// open until those names are read.
//
// Pure apart from the actions it is handed, so it is tested with fakes.

import { errorCopy } from './error-copy.js'
import { FAILED } from './stop-tree.js'
import { descendantsOf, nameOf } from './team.js'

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

function failuresOf(said, list) {
  return [...said.values()]
    .filter((m) => m.outcome === FAILED)
    .map((m) => ({ id: m.id, name: nameFor(m.id, list, said), reason: m.reason ?? null }))
}

/**
 * The chats an archive answer hides, from the list read after the answer:
 * - 'leave': the chat alone;
 * - 'with': the chat and everyone under it now;
 * - 'stop': the chat and every member the stop left down, the workers it
 *   found that the list had not shown yet included. A member that did not
 *   stop (the chat itself too) is not hidden, and is named in `failures`.
 */
export function archivePlan(choice, id, sessions, outcome = null) {
  const list = Array.isArray(sessions) ? sessions : []
  const team = descendantsOf(list, id).map(({ session }) => session.id)
  if (choice === 'leave') return { archive: [id], failures: [] }
  if (choice !== 'stop') return { archive: [id, ...team], failures: [] }
  const said = outcomes(outcome)
  const failures = failuresOf(said, list)
  const failed = new Set(failures.map((f) => f.id))
  const archive = [...new Set([id, ...team, ...said.keys()])].filter((one) => !failed.has(one))
  return { archive, failures }
}

/** Answer an archive question: stop first when the answer says so, then read the list. */
export async function archiveTeam({ id, choice, sessions, stopTree }) {
  const outcome = choice === 'stop' ? await stopTree(id, { includeSelf: true }) : null
  return archivePlan(choice, id, sessions(), outcome)
}

/**
 * "Delete all": stop the lead with its team, read the list, then delete
 * every member the stop left down, each before the one that started it
 * (workers found only by the stop first, being the newest), and the lead
 * last. Resolves `{ gone, failures, leadError }`: the ids deleted, every
 * chat that stayed with its reason, and what to tell the one who asked when
 * the lead itself stayed.
 */
export async function deleteTeam({ id, sessions, stopTree, deleteOne }) {
  const outcome = await stopTree(id, { includeSelf: true })
  const list = sessions()
  const said = outcomes(outcome)
  const failures = failuresOf(said, list)
  const failed = new Set(failures.map((f) => f.id))
  const tree = descendantsOf(list, id).map(({ session }) => session.id)
  const known = new Set(tree)
  const found = [...said.keys()].filter((one) => one !== id && !known.has(one))
  const order = [...found, ...[...tree].reverse()].filter((one) => !failed.has(one))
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
  if (failed.has(id)) {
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

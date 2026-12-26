// What becomes of a lead's workers when the lead is archived or deleted:
// the team as it stands after the answer, stopped first where the answer
// says so, and only the members that are down are hidden or deleted. The
// ones that did not go are named in the question's own slot.

import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'
import {
  STARTED_DURING_STOP,
  answeredAsk,
  archivePlan,
  archiveTeam,
  deleteTeam,
  namedWorkers,
  settledAsk,
  teardownFailure,
  teardownLine,
} from './team-teardown.js'

const s = (id, status, parent = null, spawned = 0) => ({
  id,
  title: `Chat ${id}`,
  status,
  executor: 'box',
  ...(parent ? { parent: { chat: parent, spawned_at: spawned } } : {}),
})

const before = [s('L', 'working'), s('w1', 'working', 'L', 1), s('w2', 'working', 'L', 2)]
// While the question was open the lead started one more, and w1 one of its own.
const after = [...before, s('w3', 'starting', 'L', 3), s('w1a', 'working', 'w1', 4)]

const outcome = (members) => ({ stopped: members.filter((m) => m.outcome === 'stopped').length, members })

test('archive all reads the team after the answer, not the one the question opened on', () => {
  assert.deepEqual(archivePlan('with', 'L', after, null).archive, ['L', 'w1', 'w1a', 'w2', 'w3'])
  assert.deepEqual(archivePlan('leave', 'L', after, null).archive, ['L'])
})

test('stop and archive all hides only the members whose stop left them down, and names the rest', () => {
  const plan = archivePlan(
    'stop',
    'L',
    after,
    outcome([
      { id: 'L', outcome: 'stopped' },
      { id: 'w1', outcome: 'stopped' },
      { id: 'w1a', outcome: 'stopped' },
      { id: 'w2', outcome: 'failed', title: 'Chat w2', reason: 'The console got no answer in time. Try again.' },
      { id: 'w3', outcome: 'not_running' },
      // Spawned after the list was read: the stop found it and took it down.
      { id: 'late', title: 'Late', outcome: 'stopped' },
    ]),
  )
  assert.deepEqual(plan.archive, ['L', 'w1', 'w1a', 'w3', 'late'])
  assert.deepEqual(plan.failures, [{ id: 'w2', name: 'Chat w2', reason: 'The console got no answer in time. Try again.' }])
})

test('a lead whose own stop failed is not hidden either', () => {
  const plan = archivePlan(
    'stop',
    'L',
    before,
    outcome([{ id: 'L', outcome: 'failed', reason: 'No.' }, { id: 'w1', outcome: 'stopped' }, { id: 'w2', outcome: 'stopped' }]),
  )
  assert.equal(plan.archive.includes('L'), false)
  assert.deepEqual(plan.failures.map((f) => f.id), ['L'])
})

test('stop and archive all stops the lead with its team, then reads the list', async () => {
  const calls = []
  let list = before
  const stopTree = async (id, options) => {
    calls.push(['stop', id, options])
    // The list read after the stop: the team is down, and the lead started
    // one more worker while it was being stopped.
    list = [s('L', 'stopped'), s('w1', 'stopped', 'L', 1), s('w2', 'stopped', 'L', 2), s('w3', 'starting', 'L', 3)]
    return outcome([{ id: 'L', outcome: 'stopped' }])
  }
  const plan = await archiveTeam({ id: 'L', choice: 'stop', sessions: () => list, stopTree })
  assert.deepEqual(calls, [['stop', 'L', { includeSelf: true }]], 'the lead goes down with its team')
  assert.deepEqual(plan.archive, ['L', 'w1', 'w2'], 'the members the list read after the stop shows down')
  assert.deepEqual(plan.failures, [{ id: 'w3', name: 'Chat w3', reason: STARTED_DURING_STOP }], 'the worker started meanwhile stays, named')
  // Any other answer stops nothing.
  const quiet = await archiveTeam({ id: 'L', choice: 'with', sessions: () => after, stopTree: () => assert.fail('no stop') })
  assert.equal(quiet.failures.length, 0)
})

test('a member the stop never named is hidden only when the list shows it down', () => {
  // An older daemon answers a bare count: the workers are stopped first and
  // the lead after, and a working lead can start one more in between. The
  // outcome names L and w1; the list read after it shows w9 working.
  const late = [s('L', 'stopped'), s('w1', 'stopped', 'L', 1), s('w9', 'working', 'L', 9)]
  const plan = archivePlan('stop', 'L', late, outcome([{ id: 'L', outcome: 'stopped' }, { id: 'w1', outcome: 'stopped' }]))
  assert.deepEqual(plan.archive, ['L', 'w1'])
  assert.deepEqual(plan.failures.map((f) => [f.id, f.reason]), [['w9', STARTED_DURING_STOP]])
  // The stop's own word wins over a list a poll behind: a worker it stopped
  // is hidden even while the list still shows it working.
  const stale = [s('L', 'working'), s('w1', 'working', 'L', 1)]
  assert.deepEqual(archivePlan('stop', 'L', stale, outcome([{ id: 'L', outcome: 'stopped' }, { id: 'w1', outcome: 'stopped' }])).archive, ['L', 'w1'])
  // A lead the stop never named and the list shows running stays too.
  const lead = archivePlan('stop', 'L', [s('L', 'working'), s('w1', 'stopped', 'L', 1)], outcome([]))
  assert.deepEqual(lead.archive, ['w1'])
  assert.deepEqual(lead.failures.map((f) => f.id), ['L'])
  assert.match(lead.failures[0].reason, /did not reach it/, 'the lead was not started meanwhile')
})

test('delete all stops the lead first, deletes deepest first, and holds back what did not stop', async () => {
  const calls = []
  let list = before
  const stopTree = async (id, options) => {
    calls.push(['stop', id, options.includeSelf])
    list = after
    return outcome([
      { id: 'L', outcome: 'stopped' },
      { id: 'w1', outcome: 'stopped' },
      { id: 'w1a', outcome: 'stopped' },
      { id: 'w2', outcome: 'failed', reason: 'It runs on another device.' },
      { id: 'w3', outcome: 'stopped' },
      { id: 'late', title: 'Late', outcome: 'stopped' },
    ])
  }
  const deleteOne = async (id) => {
    calls.push(['delete', id])
    if (id === 'w3') throw Object.assign(new Error('only synced chats can be deleted'), { status: 409 })
  }
  const out = await deleteTeam({ id: 'L', sessions: () => list, stopTree, deleteOne })
  assert.deepEqual(calls[0], ['stop', 'L', true], 'the stop comes before the first delete')
  const deletes = calls.filter((c) => c[0] === 'delete').map((c) => c[1])
  assert.deepEqual(deletes, ['late', 'w3', 'w1a', 'w1', 'L'], 'every worker before its lead, the lead last')
  assert.equal(deletes.includes('w2'), false, 'a member that did not stop is not deleted')
  assert.deepEqual([...out.gone].sort(), ['L', 'late', 'w1', 'w1a'])
  assert.deepEqual(out.failures.map((f) => [f.id, f.name]), [
    ['w2', 'Chat w2'],
    ['w3', 'Chat w3'],
  ])
  assert.match(out.failures[1].reason, /only synced chats/)
  assert.equal(out.leadError, null)
})

test('delete all leaves a worker started while the team was stopping, and names it', async () => {
  // The same late start, on the way to deleting the team: deleting w9 would
  // tombstone a chat that is running.
  const deleted = []
  const out = await deleteTeam({
    id: 'L',
    sessions: () => [s('L', 'stopped'), s('w1', 'stopped', 'L', 1), s('w9', 'starting', 'L', 9)],
    stopTree: async () => outcome([{ id: 'L', outcome: 'stopped' }, { id: 'w1', outcome: 'stopped' }]),
    deleteOne: async (id) => deleted.push(id),
  })
  assert.deepEqual(deleted, ['w1', 'L'], 'never the running worker')
  assert.deepEqual(out.failures, [{ id: 'w9', name: 'Chat w9', reason: STARTED_DURING_STOP }])
  assert.equal(out.leadError, null)
  // A lead the stop never named that the list shows running is not deleted.
  const kept = []
  const lead = await deleteTeam({
    id: 'L',
    sessions: () => [s('L', 'working'), s('w1', 'stopped', 'L', 1)],
    stopTree: async () => outcome([]),
    deleteOne: async (id) => kept.push(id),
  })
  assert.deepEqual(kept, ['w1'])
  assert.match(lead.leadError.message, /did not stop/)
})

test('a lead that did not stop is not deleted, and says so to the one who asked', async () => {
  const deleted = []
  const out = await deleteTeam({
    id: 'L',
    sessions: () => before,
    stopTree: async () => outcome([{ id: 'L', outcome: 'failed', reason: 'No.' }, { id: 'w1', outcome: 'stopped' }, { id: 'w2', outcome: 'stopped' }]),
    deleteOne: async (id) => deleted.push(id),
  })
  assert.deepEqual(deleted, ['w2', 'w1'])
  assert.equal(out.gone.has('L'), false)
  assert.deepEqual(out.failures.map((f) => f.id), ['L'])
  assert.match(out.leadError.message, /did not stop/)
  // A lead whose delete is refused hands the refusal back as it came.
  const refused = Object.assign(new Error('sign in to OpenRemote Cloud first'), { status: 409 })
  const second = await deleteTeam({
    id: 'L',
    sessions: () => before,
    stopTree: async () => outcome([{ id: 'L', outcome: 'stopped' }]),
    deleteOne: async (id) => {
      if (id === 'L') throw refused
    },
  })
  assert.equal(second.leadError, refused)
})

test('a finished team on a machine that cannot be reached is deleted whole', async () => {
  // Nothing is running, so there is nothing to stop; the stop request fails
  // because the machine is offline, and that must not hold the lead back.
  const { stopTree } = await import('./stop-tree.js')
  const finished = [s('L', 'stopped'), s('w1', 'stopped', 'L', 1), s('w2', 'failed', 'L', 2)]
  const offline = { stopTree: () => Promise.reject(Object.assign(new Error('Build box is offline'), { status: 503 })), stop: () => assert.fail('no per-member stops') }
  const deleted = []
  const out = await deleteTeam({
    id: 'L',
    sessions: () => finished,
    stopTree: (id, options) => stopTree(offline, { chatId: id, sessions: finished, ...options }),
    deleteOne: async (id) => deleted.push(id),
  })
  assert.deepEqual(deleted, ['w2', 'w1', 'L'])
  assert.equal(out.leadError, null)
  assert.deepEqual(out.failures, [])
})

test('the question stays open while a stop or a delete works, and closes when everything went', () => {
  const ask = { id: 'L', action: 'archive', resolve: () => {} }
  assert.equal(answeredAsk(ask, 'with'), null)
  assert.equal(answeredAsk(ask, 'leave'), null)
  assert.equal(answeredAsk(ask, null), null)
  assert.deepEqual(answeredAsk(ask, 'stop'), { ...ask, phase: 'working', choice: 'stop' })
  assert.equal(answeredAsk({ ...ask, action: 'delete' }, 'delete').phase, 'working')
  const working = answeredAsk(ask, 'stop')
  assert.equal(settledAsk(working, 'L', []), null)
  assert.deepEqual(settledAsk(working, 'L', [{ id: 'w2' }]).failures, [{ id: 'w2' }])
  assert.equal(settledAsk(working, 'L', [{ id: 'w2' }]).phase, 'done')
  assert.equal(settledAsk(working, 'other', []), working, 'another question is left alone')
  // Closing it while it works would hide what did not go.
  assert.equal(answeredAsk(working, null), working)
})

test('the slot says what is happening, then what did not go', () => {
  assert.equal(teardownLine({ action: 'archive', phase: 'working' }, 6), 'Stopping 6 chats.')
  assert.equal(teardownLine({ action: 'delete', phase: 'working' }, 1), 'Stopping and deleting 1 chat.')
  assert.equal(teardownLine({ action: 'archive', phase: 'done', failures: [{}] }), '1 chat did not stop, so it stays in the list.')
  assert.equal(teardownLine({ action: 'archive', phase: 'done', failures: [{}, {}] }), '2 chats did not stop, so they stay in the list.')
  assert.equal(teardownLine({ action: 'delete', phase: 'done', failures: [{}] }), '1 chat was not deleted and stays in the list.')
  assert.equal(teardownLine({ action: 'delete', phase: 'done', failures: [{}, {}, {}] }), '3 chats were not deleted and stay in the list.')
  assert.equal(teardownLine({ action: 'archive' }), '')
})

test('work that throws still settles the question, on one row that says why', () => {
  const rows = teardownFailure('L', [s('L', 'working')], Object.assign(new Error('boom'), { status: 500 }))
  assert.equal(rows.length, 1)
  assert.equal(rows[0].id, 'L')
  assert.equal(rows[0].name, 'Chat L')
  assert.ok(rows[0].reason)
  assert.equal(teardownFailure('ghost', null, new Error('x'))[0].name, 'A chat')
})

// ---- the wiring ----

const source = (file) => readFileSync(new URL(`./${file}`, import.meta.url), 'utf8')

for (const [file, label] of [
  ['state/console.jsx', 'the desktop console'],
  ['web/console.jsx', 'the web console'],
]) {
  test(`${label} archives and deletes a team from the list read after the answer, through the shared rules`, () => {
    const console = source(file)
    assert.match(console, /from '\.\.\/team-teardown\.js'/)
    assert.match(console, /await archiveTeam\(\{ id, choice, sessions: \(\) => sessionsRef\.current, stopTree \}\)/)
    assert.match(console, /await deleteTeam\(\{\s*id,\s*sessions: \(\) => sessionsRef\.current,\s*stopTree,/)
    assert.match(console, /settleTeamAsk\(id, failures\)/)
    // Work that throws still settles the question, so it is never stuck on
    // "Stopping" with every way out disabled.
    assert.equal((console.match(/settleTeamAsk\(id, teardownFailure\(id, sessionsRef\.current, err\)\)/g) ?? []).length, 2)
    assert.match(console, /return answeredAsk\(current, choice\)/)
    // The old snapshot loops are gone: no archive of the pre-answer team and
    // no swallowed delete.
    assert.doesNotMatch(console, /for \(const \{ session \} of team\) applyArchived/)
    assert.doesNotMatch(console, /for \(const \{ session \} of \[\.\.\.team\]\.reverse\(\)\)/)
  })
}

test('the question names the workers, and counts only a long tail', () => {
  const team = (n) => Array.from({ length: n }, (_, i) => ({ session: { id: `w${i}`, title: `Worker ${i}` } }))
  assert.deepEqual(namedWorkers(team(2)), { names: ['Worker 0', 'Worker 1'], more: 0 })
  assert.equal(namedWorkers(team(7)).names.length, 7, 'a last one takes no more room than its count')
  assert.deepEqual([namedWorkers(team(9)).names.length, namedWorkers(team(9)).more], [6, 3])
  assert.match(source('LeadWorkersModal.jsx'), /names\.map\(\(name, i\) =>/)
})

test('the question shows the work and what did not go in its own slot, and cannot be closed while it works', () => {
  const modal = source('LeadWorkersModal.jsx')
  assert.match(modal, /const working = ask\.phase === 'working'/)
  assert.match(modal, /const done = ask\.phase === 'done'/)
  assert.match(modal, /<MotionFold open=\{working \|\| done\}>/)
  assert.match(modal, /teardownLine\(ask, /)
  assert.match(modal, /className="ctx-modal-failure-name pv"/)
  assert.match(modal, /const cancel = \(\) => \{\s*if \(!working\) answerTeamAsk\(null\)\s*\}/)
  assert.match(modal, /disabled=\{working\}/)
})

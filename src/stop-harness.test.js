// Stopping one harness's chats: who is offered, in what order, what the page
// and the confirm say, and what the outcome sentence names. Every rule here
// is either a number a person reads before pressing or a sentence they read
// after.

import assert from 'node:assert/strict'
import test from 'node:test'
import { runStop, stopSummary } from './stop-everything.js'
import {
  HARNESS_EMPTY_LINE,
  HARNESS_EMPTY_LINE_EVERYWHERE,
  HARNESS_PICK_LINE,
  HARNESS_STOP_NAME,
  harnessOthersAside,
  harnessQuestion,
  harnessStopSub,
  harnessStopping,
  harnessStops,
  harnessSummary,
  harnessTargets,
} from './stop-harness.js'

// A session as the daemon lists it: the harness that runs it, its status,
// and the device a synced chat runs on (`executor`, null for a private chat
// here).
const session = (over = {}) => ({
  id: 's1',
  harness: 'claude',
  status: 'working',
  executor: null,
  title: 'A task',
  created_at: 1,
  ...over,
})

test('only harnesses with a chat this computer can stop are offered', () => {
  const rows = harnessStops(
    [
      session({ id: 'a', harness: 'claude' }),
      // All of this one runs on another computer: nothing to stop here.
      session({ id: 'b', harness: 'codex', executor: 'box' }),
      // Not running: not part of any stop.
      session({ id: 'c', harness: 'grok', status: 'idle' }),
      // A sync that the daemon holds for another computer only.
      session({ id: 'd', harness: 'pi', status: 'waiting', executor: 'box' }),
    ],
    { thisDevice: 'me' },
  )
  assert.deepEqual(rows.map((r) => r.id), ['claude'])
  assert.deepEqual(rows[0], { id: 'claude', name: 'Claude Code', count: 1, elsewhere: 0 })
})

test('a harness keeps its chats that run elsewhere, counted apart', () => {
  const rows = harnessStops(
    [
      session({ id: 'a', harness: 'claude' }),
      session({ id: 'b', harness: 'claude', executor: 'box' }),
      session({ id: 'c', harness: 'claude', executor: 'me' }),
      session({ id: 'd', harness: 'claude', executor: 'box' }),
    ],
    { thisDevice: 'me' },
  )
  assert.equal(rows.length, 1)
  assert.equal(rows[0].count, 2, 'the two this computer holds')
  assert.equal(rows[0].elsewhere, 2, 'and the two it does not')
})

test('the order is the count first, then the harness name', () => {
  const rows = harnessStops([
    session({ id: 'a', harness: 'grok' }),
    session({ id: 'b', harness: 'claude' }),
    session({ id: 'c', harness: 'claude' }),
    session({ id: 'd', harness: 'codex' }),
    session({ id: 'e', harness: 'codex' }),
    session({ id: 'f', harness: 'codex' }),
  ])
  assert.deepEqual(rows.map((r) => r.id), ['codex', 'claude', 'grok'])
  // Ties keep a stable order: the console's name for the harness.
  const tie = harnessStops([session({ id: 'a', harness: 'pi' }), session({ id: 'b', harness: 'agy' })])
  assert.deepEqual(tie.map((r) => r.id), ['agy', 'pi'], 'Antigravity before Pi Agent')
})

test('the empty case offers nothing at all', () => {
  assert.deepEqual(harnessStops([]), [])
  assert.deepEqual(harnessStops(null), [])
  // Running chats, all elsewhere: still nothing this page could stop.
  assert.deepEqual(harnessStops([session({ executor: 'box' })], { thisDevice: 'me' }), [])
  // Not running, whatever the harness.
  assert.deepEqual(harnessStops([session({ status: 'idle' }), session({ status: 'stopped' })]), [])
})

test("an app's idle lead goes with its running workers, so their reports cannot start it again", () => {
  const rows = [
    session({ id: 'L', status: 'idle', created_at: 1 }),
    session({ id: 'w', status: 'working', parent: { chat: 'L' }, created_at: 2 }),
    // Another app's lead, idle, with this app's worker under it: that worker
    // is stopped on its own, and the other app's lead is left alone.
    session({ id: 'C', harness: 'codex', status: 'idle', created_at: 3 }),
    session({ id: 'cw', status: 'starting', parent: { chat: 'C' }, created_at: 4 }),
  ]
  const [claude] = harnessStops(rows, { thisDevice: 'me' })
  assert.equal(claude.id, 'claude')
  assert.equal(claude.count, 3, 'the lead, its worker, and the starting worker under the other app')
  assert.equal(harnessStops(rows).some((row) => row.id === 'codex'), false, 'nothing of Codex is running')
})

test("another app's workers under an app's chats go with them, and are named apart", async () => {
  // A lead's stop takes down every chat under it, whatever App runs each,
  // so the Codex worker under this Claude Code lead stops too. The question
  // says so, and the outcome does not count it as Claude Code's.
  const rows = [
    session({ id: 'L', status: 'working', created_at: 1 }),
    session({ id: 'b1', harness: 'codex', status: 'working', parent: { chat: 'L' }, created_at: 2 }),
  ]
  const plan = harnessTargets(rows, 'claude', { thisDevice: 'me' })
  assert.deepEqual(plan.stoppable.map((s) => s.id), ['L'])
  assert.deepEqual(plan.others.map((s) => s.id), ['b1'])
  assert.equal(harnessQuestion('Claude Code', plan.stoppable.length), 'Stop 1 chat in Claude Code?')
  assert.equal(harnessOthersAside(plan.others, plan.stoppable.length), 'One Codex worker under it will stop too.')
  const counts = await runStop(plan, async () => ({
    members: [
      { id: 'L', outcome: 'stopped' },
      { id: 'b1', outcome: 'stopped' },
    ],
  }))
  assert.equal(counts.stopped, 1)
  assert.equal(counts.others, 1)
  assert.equal(harnessSummary({ name: 'Claude Code', ...counts }), 'Stopped 1 chat in Claude Code. One more worker under it stopped too.')
})

test("an app's chat under another app's worker in its own team is stopped once, with the team", () => {
  const rows = [
    session({ id: 'L', status: 'idle', created_at: 1 }),
    session({ id: 'b1', harness: 'codex', status: 'working', parent: { chat: 'L' }, created_at: 2 }),
    session({ id: 'c2', status: 'working', parent: { chat: 'b1' }, created_at: 3 }),
  ]
  const plan = harnessTargets(rows, 'claude')
  assert.deepEqual(plan.teams.map((t) => t.root.id), ['L'], 'one stop, from the top')
  assert.deepEqual(plan.stoppable.map((s) => s.id), ['L', 'c2'])
  assert.deepEqual(plan.others.map((s) => s.id), ['b1'])
})

test('the aside names the other apps, and says nothing when there are none', () => {
  const codex = (id) => session({ id, harness: 'codex' })
  assert.equal(harnessOthersAside([], 2), '')
  assert.equal(harnessOthersAside([codex('a'), codex('b')], 3), 'Two Codex workers under them will stop too.')
  assert.equal(
    harnessOthersAside([codex('a'), session({ id: 'g', harness: 'grok' })], 1),
    'Two workers of other apps under it will stop too.',
  )
  assert.equal(harnessSummary({ name: 'Claude Code', stopped: 2, others: 3 }), 'Stopped 2 chats in Claude Code. Three more workers under them stopped too.')
  assert.equal(harnessSummary({ name: 'Claude Code', stopped: 0, others: 1, gone: 1 }), 'Nothing was stopped in Claude Code. One worker under them stopped. One was already gone.')
})

test('a console that runs no chats offers every app whose chats it can reach', () => {
  const rows = harnessStops([session({ id: 'a', executor: 'box' }), session({ id: 'b', harness: 'codex', executor: 'off' })], {
    thisDevice: 'phone',
    everywhere: true,
    reachable: (s) => s.executor !== 'off',
  })
  assert.deepEqual(rows.map((r) => r.id), ['claude'])
  assert.equal(rows[0].count, 1)
})

test('the root row says how much work the page would end', () => {
  assert.equal(harnessStopSub([{ id: 'claude', name: 'Claude Code', count: 2 }]), '2 chats in Claude Code')
  assert.equal(harnessStopSub([{ id: 'claude', name: 'Claude Code', count: 1 }]), '1 chat in Claude Code')
  assert.equal(
    harnessStopSub([
      { id: 'codex', name: 'Codex', count: 3 },
      { id: 'claude', name: 'Claude Code', count: 2 },
    ]),
    '5 chats in 2 apps',
  )
  assert.equal(harnessStopSub([]), '')
})

test('the page and the confirm say the scope and the count', () => {
  assert.equal(HARNESS_STOP_NAME, "Stop one app's chats")
  assert.equal(
    HARNESS_PICK_LINE,
    'Only chats running on this computer can stop; the rest keep running.',
  )
  assert.equal(harnessQuestion('Claude Code', 1), 'Stop 1 chat in Claude Code?')
  assert.equal(harnessQuestion('Claude Code', 3), 'Stop 3 chats in Claude Code?')
  assert.equal(harnessStopping('Claude Code', 1), 'Stopping 1 chat in Claude Code.')
  assert.equal(harnessStopping('Claude Code', 3), 'Stopping 3 chats in Claude Code.')
  // A console that runs no chats has no "this computer" to speak of.
  assert.equal(HARNESS_EMPTY_LINE, 'Nothing is running on this computer any more.')
  assert.equal(HARNESS_EMPTY_LINE_EVERYWHERE, 'Nothing is running any more.')
})

test('the outcome names the harness and keeps stop-everything sentences verbatim', () => {
  assert.equal(harnessSummary({ name: 'Claude Code', stopped: 2 }), 'Stopped 2 chats in Claude Code.')
  assert.equal(harnessSummary({ name: 'Claude Code', stopped: 1 }), 'Stopped 1 chat in Claude Code.')
  // The skipped, gone and failed sentences are the stop-all ones, unchanged.
  assert.equal(
    harnessSummary({ name: 'Claude Code', stopped: 2, elsewhere: 1 }),
    'Stopped 2 chats in Claude Code. One is on another computer, so it kept running.',
  )
  assert.equal(
    harnessSummary({ name: 'Claude Code', stopped: 1, gone: 2, failed: 1 }),
    'Stopped 1 chat in Claude Code. Two were already gone. One did not answer.',
  )
  // Nothing stoppable, only chats elsewhere: said without pretending.
  assert.equal(
    harnessSummary({ name: 'Claude Code', stopped: 0, elsewhere: 2 }),
    'Nothing was stopped in Claude Code. Two are on other computers, so they kept running.',
  )
  assert.equal(harnessSummary({ name: 'Claude Code' }), 'Nothing was stopped in Claude Code.')
  assert.equal(
    harnessSummary({ name: 'Claude Code', stopped: 1, unreachable: 1 }),
    'Stopped 1 chat in Claude Code. One is on a computer that cannot be reached, so it was not stopped.',
  )
})

test('every tail sentence is the one stop-everything composes for the same counts', () => {
  // The point of reusing rather than forking: my head plus their words is the
  // sentence; nothing here paraphrases their copy.
  for (const counts of [
    { stopped: 3, elsewhere: 1, gone: 1, failed: 1 },
    { stopped: 0, elsewhere: 3 },
    { stopped: 2, gone: 2 },
    { stopped: 0 },
  ]) {
    const theirs = stopSummary(counts)
    const mine = harnessSummary({ name: 'Claude Code', ...counts })
    const tail = theirs.replace(/^[^.]*\.\s*/, '')
    assert.equal(mine.endsWith(tail), true, `tail of ${JSON.stringify(counts)} is theirs`)
  }
})

// Stop everything: which chats count as running, the order they are named
// in, the copies the palette shows at each step, and the sentence that
// settles what actually happened. The palette half is a source-text wiring
// test, the style this repo uses where no renderer exists.

import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'
import {
  NAMED_CAP,
  elsewhereAside,
  isRunning,
  namedChats,
  namedFailures,
  orderForStop,
  runStop,
  runningLabel,
  stopQuestion,
  stopSummary,
  stopTargets,
  stoppingLine,
  chatPlaces,
  placesAside,
  unreachableAside,
} from './stop-everything.js'

const session = (over = {}) => ({
  id: 's1',
  title: 'Triage the failing tests',
  harness: 'claude',
  status: 'working',
  created_at: 100,
  updated_at: 900,
  // The daemon's own field: the device a synced chat runs on, null for a
  // private chat on this computer. Rows never carry a `device_id`.
  executor: null,
  ...over,
})

test('running is working or waiting, and nothing else', () => {
  assert.equal(isRunning(session()), true)
  assert.equal(isRunning(session({ status: 'waiting' })), true)
  for (const status of ['starting', 'idle', 'stopped', 'failed', undefined]) {
    assert.equal(isRunning(session({ status })), false, String(status))
  }
  assert.equal(isRunning(null), false)
})

test('a session handed in with the console word is running too', () => {
  // The console prints "running" for the daemon's working, and a session row
  // that came back through a chat record carries that word. It is the same
  // chat: the stop command must count it rather than assume the daemon's
  // spelling, or the one chat that is burning the meter is left out of the
  // count, the question and the stop.
  assert.equal(isRunning(session({ status: 'running' })), true, 'the display word')
  const { running, stoppable } = stopTargets([session({ id: 'live', status: 'running' })])
  assert.deepEqual(running.map((s) => s.id), ['live'])
  assert.deepEqual(stoppable.map((s) => s.id), ['live'])
})

test('the oldest work is named first', () => {
  const list = [
    session({ id: 'b', created_at: 200 }),
    session({ id: 'c', created_at: 100 }),
    session({ id: 'a', created_at: 300 }),
  ]
  assert.deepEqual(orderForStop(list).map((s) => s.id), ['c', 'b', 'a'])
})

test('ties fall back to last activity, then to the title, so the order is stable', () => {
  const list = [
    session({ id: 'x', created_at: 100, updated_at: 500, title: 'b' }),
    session({ id: 'y', created_at: 100, updated_at: 400, title: 'a' }),
    session({ id: 'z', created_at: 100, updated_at: 400, title: 'c' }),
  ]
  assert.deepEqual(orderForStop(list).map((s) => s.id), ['y', 'z', 'x'])
})

test('a chat with no timestamps is named last, not first', () => {
  const list = [session({ id: 'none', created_at: undefined, updated_at: undefined }), session({ id: 'older', created_at: 5 })]
  assert.deepEqual(orderForStop(list).map((s) => s.id), ['older', 'none'])
})

test('a private chat and a chat on this computer are stoppable; another device is named and skipped', () => {
  const { running, stoppable, elsewhere } = stopTargets(
    [
      session({ id: 'here', executor: null }),
      session({ id: 'this', executor: 'dev-1' }),
      session({ id: 'there', executor: 'dev-2' }),
      session({ id: 'idle', status: 'idle' }),
    ],
    { thisDevice: 'dev-1' },
  )
  assert.equal(running.length, 3)
  assert.deepEqual(stoppable.map((s) => s.id), ['here', 'this'])
  assert.deepEqual(elsewhere.map((s) => s.id), ['there'])
})

test('with no device identity, a synced chat is treated as elsewhere rather than guessed at', () => {
  const { stoppable, elsewhere } = stopTargets([session({ id: 'there', executor: 'dev-2' })], {})
  assert.deepEqual(stoppable, [])
  assert.deepEqual(elsewhere.map((s) => s.id), ['there'])
})

test('a chat on another computer is told apart by the field the daemon sends', () => {
  // The rows the daemon lists carry `executor`. Splitting on a field no row
  // has put every chat on every computer in the stop, while the page said
  // the rest would keep running.
  const { stoppable, elsewhere } = stopTargets(
    [
      { id: 'there', status: 'working', executor: 'dev-2', created_at: 1 },
      { id: 'here', status: 'working', executor: null, created_at: 2 },
    ],
    { thisDevice: 'dev-1' },
  )
  assert.deepEqual(stoppable.map((s) => s.id), ['here'])
  assert.deepEqual(elsewhere.map((s) => s.id), ['there'])
})

// A lead that ended its turn and waits for reports is idle; a worker still
// booting is starting. Both belong in the stop with the working workers.
const lead = (over = {}) => session({ id: 'L', title: 'Lead', status: 'idle', created_at: 10, ...over })
const worker = (id, status, parent = 'L', over = {}) =>
  session({ id, title: `Worker ${id}`, status, parent: { chat: parent, spawned_at: 0 }, ...over })

test('a team is stopped from its root: the idle lead and the starting workers are in the plan, the lead first', () => {
  const plan = stopTargets([
    worker('w1', 'working', 'L', { created_at: 30 }),
    lead(),
    worker('w2', 'starting', 'L', { created_at: 20 }),
  ])
  assert.deepEqual(plan.stoppable.map((s) => s.id), ['L', 'w2', 'w1'])
  assert.deepEqual(plan.teams.map((t) => t.root.id), ['L'], 'one stop, from the root')
  assert.deepEqual(plan.teams[0].members.map((s) => s.id), ['L', 'w2', 'w1'])
  // The row's count is the work that is live: the idle lead is not running.
  assert.deepEqual(plan.running.map((s) => s.id).sort(), ['w1', 'w2'])
})

test('a team deeper than one level keeps each level after the one above it', () => {
  const plan = stopTargets([
    lead({ status: 'working' }),
    worker('w1', 'idle', 'L', { created_at: 20 }),
    worker('w1a', 'working', 'w1', { created_at: 25 }),
    worker('w2', 'working', 'L', { created_at: 40 }),
  ])
  assert.deepEqual(plan.stoppable.map((s) => s.id), ['L', 'w1', 'w2', 'w1a'])
  assert.deepEqual(plan.teams.map((t) => t.root.id), ['L'])
})

test('a live worker under a down one goes with the live lead above both, so each chat is in one team', () => {
  // The daemon's stop of a lead walks every chat under it, down ones
  // included, so A1 is taken down by L's stop. Made a root of its own, it
  // was stopped twice at once.
  const plan = stopTargets([
    lead(),
    worker('A', 'stopped', 'L', { created_at: 20 }),
    worker('A1', 'working', 'A', { created_at: 30 }),
    worker('w', 'working', 'L', { created_at: 40 }),
  ])
  assert.deepEqual(plan.teams.map((t) => t.root.id), ['L'])
  assert.deepEqual(plan.stoppable.map((s) => s.id), ['L', 'w', 'A1'], 'each level after the one above it')
  // With nothing live above it, such a worker is a root of its own.
  const alone = stopTargets([session({ id: 'X', status: 'stopped' }), worker('X1', 'working', 'X')])
  assert.deepEqual(alone.teams.map((t) => t.root.id), ['X1'])
})

test('the running chats this computer runs are counted apart, for what a restart would stop', () => {
  const plan = stopTargets(
    [lead(), worker('w1', 'working'), worker('w2', 'starting'), session({ id: 'far', executor: 'box' }), session({ id: 'mine', executor: 'me' })],
    { thisDevice: 'me' },
  )
  assert.deepEqual(plan.runningHere.map((s) => s.id).sort(), ['mine', 'w1', 'w2'], 'not the idle lead, not the chat elsewhere')
})

test('nothing busy, nothing stopped: an idle chat, an idle team, and the members that are down stay out', () => {
  const plan = stopTargets([
    session({ id: 'alone', status: 'idle' }),
    lead(),
    worker('w1', 'idle'),
    worker('w2', 'stopped'),
  ])
  assert.deepEqual(plan.stoppable, [])
  assert.deepEqual(plan.teams, [])
  assert.deepEqual(plan.running, [])
})

test('a team runs where its lead runs: a team on another computer is skipped whole, and its running chats are counted', () => {
  const plan = stopTargets(
    [lead({ executor: 'box' }), worker('w1', 'working', 'L', { executor: 'box' }), session({ id: 'mine', created_at: 99 })],
    { thisDevice: 'me' },
  )
  assert.deepEqual(plan.stoppable.map((s) => s.id), ['mine'])
  // "One more is on another computer and will keep running": the idle lead
  // is not running, so it is not one of them.
  assert.deepEqual(plan.elsewhere.map((s) => s.id), ['w1'])
  const away = stopTargets([lead({ executor: 'gone-box' }), worker('w1', 'working', 'L', { executor: 'gone-box' })], {
    thisDevice: 'phone',
    everywhere: true,
    reachable: () => false,
  })
  assert.deepEqual(away.unreachable.map((s) => s.id), ['w1'])
})

test('a console that runs no chats of its own stops them where they run, and names the ones it cannot reach', () => {
  // The web console and the phone are never where a chat runs: skipping
  // every chat on another computer would make the command do nothing there.
  const rows = [
    lead({ executor: 'box', status: 'working' }),
    worker('w1', 'working', 'L', { executor: 'box' }),
    session({ id: 'far', executor: 'gone-box', created_at: 50 }),
  ]
  const reachable = (s) => s.executor !== 'gone-box'
  const plan = stopTargets(rows, { thisDevice: 'phone', everywhere: true, reachable })
  assert.deepEqual(plan.stoppable.map((s) => s.id), ['L', 'w1'])
  assert.deepEqual(plan.elsewhere, [])
  assert.deepEqual(plan.unreachable.map((s) => s.id), ['far'])
})

test('each team is stopped once, with its root, and the outcome counts what the daemon said', async () => {
  const plan = stopTargets([
    lead(),
    worker('w1', 'working'),
    worker('w2', 'starting'),
    session({ id: 'solo', created_at: 5 }),
    session({ id: 'broken', created_at: 6 }),
  ])
  const calls = []
  const stopTree = async (id, options) => {
    calls.push([id, options])
    if (id === 'broken') throw Object.assign(new Error('boom'), { status: 500 })
    if (id === 'solo') return { members: [{ id: 'solo', outcome: 'not_running' }] }
    return {
      members: [
        { id: 'L', outcome: 'stopped' },
        { id: 'w1', outcome: 'failed', reason: 'It runs on another device.' },
        // w2 is not in the answer: it had ended before the stop reached it.
        // A worker spawned after the list was read is stopped all the same.
        { id: 'late', title: 'Late worker', outcome: 'stopped' },
        { id: 'old', outcome: 'not_running' },
      ],
    }
  }
  const out = await runStop(plan, stopTree)
  assert.deepEqual(calls.map(([id]) => id).sort(), ['L', 'broken', 'solo'])
  assert.ok(calls.every(([, options]) => options.includeSelf === true), 'each root goes down with its team')
  assert.equal(out.stopped, 2, 'the lead and the late worker')
  assert.equal(out.gone, 2, 'w2 and solo')
  assert.equal(out.failed, 2, 'w1, and the root whose stop threw')
  assert.deepEqual(out.failures.map((f) => f.id).sort(), ['broken', 'w1'])
  assert.equal(out.failures.find((f) => f.id === 'w1').name, 'Worker w1')
  assert.equal(out.failures.find((f) => f.id === 'w1').reason, 'It runs on another device.')
})

test('the ones that did not stop are named with their reason, capped like the names above them', () => {
  const failures = Array.from({ length: 6 }, (_, i) => ({ id: `f${i}`, name: `Chat ${i}`, reason: 'No.' }))
  const { rows, more } = namedFailures(failures)
  assert.equal(rows.length, NAMED_CAP)
  assert.equal(more, 2)
  assert.deepEqual(rows[0], { id: 'f0', name: 'Chat 0', reason: 'No.' })
})

test('the question names the number', () => {
  assert.equal(stopQuestion(1), 'Stop 1 chat?')
  assert.equal(stopQuestion(3), 'Stop 3 chats?')
})

test('the names are capped, and the rest is counted', () => {
  const chats = Array.from({ length: 7 }, (_, i) => session({ id: `s${i}`, title: `Chat ${i}` }))
  const { rows, more } = namedChats(chats)
  assert.equal(rows.length, NAMED_CAP)
  assert.equal(more, 3)
  assert.deepEqual(rows.map((r) => r.name), ['Chat 0', 'Chat 1', 'Chat 2', 'Chat 3'])
  assert.deepEqual(namedChats(chats.slice(0, 2)), { rows: [{ id: 's0', name: 'Chat 0', harness: 'claude' }, { id: 's1', name: 'Chat 1', harness: 'claude' }], more: 0 })
  assert.equal(namedChats([session({ title: null })]).rows[0].name, 'A new task')
})

test('while the stops land, the line says so', () => {
  assert.equal(stoppingLine(3), 'Stopping 3.')
  assert.equal(stoppingLine(1), 'Stopping 1.')
})

test('the outcome sentence says what actually happened', () => {
  // The sentence from the plan, word for word.
  assert.equal(
    stopSummary({ stopped: 2, elsewhere: 1 }),
    'Stopped 2. One is on another computer, so it kept running.',
  )
  assert.equal(stopSummary({ stopped: 3 }), 'Stopped 3.')
  assert.equal(
    stopSummary({ stopped: 0, elsewhere: 2 }),
    'Nothing was stopped. Two are on other computers, so they kept running.',
  )
  assert.equal(stopSummary({ stopped: 2, gone: 1 }), 'Stopped 2. One was already gone.')
  assert.equal(stopSummary({ stopped: 2, gone: 2 }), 'Stopped 2. Two were already gone.')
  assert.equal(stopSummary({ stopped: 2, failed: 1 }), 'Stopped 2. One did not answer.')
  assert.equal(
    stopSummary({ stopped: 1, elsewhere: 1, gone: 1, failed: 1 }),
    'Stopped 1. One is on another computer, so it kept running. One was already gone. One did not answer.',
  )
})

test('a chat on a computer that cannot be reached is named on its own, not as one that did not answer', () => {
  assert.equal(
    stopSummary({ stopped: 2, unreachable: 1 }),
    'Stopped 2. One is on a computer that cannot be reached, so it was not stopped.',
  )
  assert.equal(
    stopSummary({ stopped: 0, unreachable: 3 }),
    'Nothing was stopped. Three are on computers that cannot be reached, so they were not stopped.',
  )
  assert.equal(unreachableAside(0), '')
  assert.equal(unreachableAside(1), 'One more is on a computer that cannot be reached, and will not be stopped.')
  assert.equal(unreachableAside(2), 'Two more are on computers that cannot be reached, and will not be stopped.')
})

test('the palette row says how much work it would end', () => {
  assert.equal(runningLabel(1), '1 running')
  assert.equal(runningLabel(4), '4 running')
})

test('chats that will keep running are said before the question is answered', () => {
  assert.equal(elsewhereAside(0), '')
  assert.equal(elsewhereAside(1), 'One more is on another computer and will keep running.')
  assert.equal(elsewhereAside(2), 'Two more are on other computers and will keep running.')
})

// ---- the palette wiring ----

const palette = readFileSync(new URL('./CommandPalette.jsx', import.meta.url), 'utf8')

test('the command is in the palette, and only while something is running', () => {
  assert.match(palette, /from '\.\/stop-everything\.js'/)
  assert.match(palette, /stopTargets\(sessions \?\? \[\], stopScope\)/)
  assert.match(palette, /targets\.running\.length\r?\n\s+\?/)
  assert.match(palette, /name: 'Stop all running chats'/)
  assert.match(palette, /run: \{ stopAll: true \}/)
})

test('choosing it asks inside the palette, and the safe answer is the first row', () => {
  assert.match(palette, /if \(r\.stopAll\) \{/)
  const keep = palette.indexOf("name: 'Keep them running'")
  const stop = palette.indexOf("name: 'Stop them'")
  assert.ok(keep > 0 && stop > keep, 'cancel comes before stop, so a stray Enter cancels')
  assert.match(palette, /stopQuestion\(/)
  assert.match(palette, /namedChats\(/)
  assert.match(palette, /elsewhereAside\(/)
  assert.match(palette, /unreachableAside\(/)
})

test('it stops each team from its root through the console team stop, never chat by chat', () => {
  // A chat-by-chat loop stopped an idle lead's workers and left the lead,
  // which their "was stopped" reports then started again. The console's
  // stopTree takes the root's whole tree down in one request, on the daemon
  // that runs it.
  assert.match(palette, /stopTree \} = useConsole\(\)/)
  assert.match(palette, /await runStop\(plan, stopTree\)/)
  assert.equal((palette.match(/stopChat\(/g) ?? []).length, 0, 'no per-chat stop left in the palette')
})

test('the outcome counts what the daemon said, and the chats that did not stop are named', () => {
  assert.match(palette, /stopSummary\(\{ stopped, elsewhere: plan\.elsewhere\.length, unreachable: plan\.unreachable\.length, unreachableOn: namesOf\(plan\.unreachable\), gone, failed \}\)/)
  assert.match(palette, /namedFailures\(/)
  assert.match(palette, /setStopFailures\(failures\)/)
  assert.match(palette, /className="kb-stop-failure-name pv"/)
})

test('a console that runs no chats stops them where they run, and only an unreachable one is skipped', () => {
  assert.match(palette, /stopsEverywhere = false/)
  assert.match(palette, /everywhere: stopsEverywhere/)
  assert.match(palette, /reachable: \(session\) => REACHABLE\.has\(chatAccess\(session, devices, thisDevice, cloud\)\)/)
  const app = readFileSync(new URL('./App.jsx', import.meta.url), 'utf8')
  const web = readFileSync(new URL('./web/WebShell.jsx', import.meta.url), 'utf8')
  assert.match(app, /stopsEverywhere=\{isMobile \|\| mode === 'cloud'\}/, 'a phone runs no chats, and Cloud shows every computer')
  assert.match(web, /<CommandPalette[\s\S]*?stopsEverywhere[\s\S]*?\/>/, 'nor does the web console')
})

test('a stop past this computer says where, and names the computers it cannot reach', () => {
  const nameOf = (id) => ({ box: 'gpu-box', web: 'hetzner-1' })[id] ?? 'this computer'
  const at = (...ids) => chatPlaces(ids.map((executor) => ({ executor })), { thisDevice: 'me', nameOf })
  assert.equal(placesAside(at(null, 'me'), 2), '', 'nothing to add while it is all here')
  assert.equal(placesAside(at('box'), 1), 'It runs on gpu-box.')
  assert.equal(placesAside(at(null, 'box', 'web', 'box'), 4), 'They run on this computer, gpu-box, and hetzner-1.')
  assert.equal(unreachableAside(1, ['gpu-box']), 'One more is on gpu-box, which cannot be reached, and will not be stopped.')
  assert.equal(
    stopSummary({ stopped: 1, unreachable: 2, unreachableOn: ['gpu-box', 'hetzner-1'] }),
    'Stopped 1. Two are on gpu-box and hetzner-1, which cannot be reached, so they were not stopped.',
  )
})

test('it says stopping first, then settles', () => {
  assert.match(palette, /stoppingLine\(/)
  assert.match(palette, /setStopPhase\('stopping'\)/)
  assert.match(palette, /setStopPhase\('done'\)/)
})

test('the Changes row the palette already had is still there', () => {
  assert.match(palette, /name: 'Changes in this chat'/)
  assert.match(palette, /run: \{ changes: reviewChat\.id \}/)
  assert.match(palette, /else if \(r\.changes\) openChanges\(r\.changes\)/)
})
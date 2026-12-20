// Stopping a team: one request to the daemon that runs it, roots first, and
// every member's outcome said, whatever the daemon answers. The fake client
// below records the order of the calls and answers the way each kind of
// daemon does.

import assert from 'node:assert/strict'
import test from 'node:test'
import { chatClient, isDown, runsElsewhere, stopEach, stopLevels, stopTree } from './stop-tree.js'

const s = (id, status, parent = null, over = {}) => ({
  id,
  title: `Chat ${id}`,
  status,
  ...(parent ? { parent: { chat: parent, spawned_at: over.spawned ?? 0 } } : {}),
  ...over,
})

// Lead L (idle, waiting for reports) with W1 working (and its own W1a), and
// W2 still starting.
const team = [
  s('L', 'idle'),
  s('W1', 'working', 'L', { spawned: 1 }),
  s('W1a', 'working', 'W1', { spawned: 2 }),
  s('W2', 'starting', 'L', { spawned: 3 }),
  s('done', 'stopped', 'L', { spawned: 4 }),
]

const fail = (status, message = `HTTP ${status}`) => Object.assign(new Error(message), { status })
// The daemon's own answer for a chat it is not running: a 404 with its words.
const gone = (id) => Object.assign(fail(404, `session ${id} is not running`), { body: { error: `session ${id} is not running` } })

function fakeClient({ tree, stop } = {}) {
  const calls = []
  return {
    calls,
    stopTree(id, options) {
      calls.push(['tree', id, options])
      return typeof tree === 'function' ? tree(id, options) : Promise.resolve(tree)
    },
    stop(id) {
      calls.push(['stop', id])
      return stop ? stop(id) : Promise.resolve({ id, status: 'stopped' })
    },
  }
}

test('the levels start at the chat itself, keep idle and starting members, and skip the ones already down', () => {
  const levels = stopLevels(team, 'L', { includeSelf: true })
  assert.deepEqual(levels.map((level) => level.map((m) => m.id)), [['L'], ['W1', 'W2'], ['W1a']])
  const below = stopLevels(team, 'L')
  assert.deepEqual(below.map((level) => level.map((m) => m.id)), [['W1', 'W2'], ['W1a']])
  // A worker that is down still leads the way to the live ones under it.
  const gap = [s('L', 'idle'), s('W', 'stopped', 'L'), s('Wa', 'working', 'W')]
  assert.deepEqual(stopLevels(gap, 'L').map((level) => level.map((m) => m.id)), [['Wa']])
  // The chat itself is asked even when the list has not seen it yet.
  assert.deepEqual(stopLevels([], 'ghost', { includeSelf: true }), [[{ id: 'ghost' }]])
})

test('a daemon that answers per member is asked once, and its answer is the outcome', async () => {
  const client = fakeClient({
    tree: {
      stopped: 3,
      members: [
        { id: 'L', title: 'Lead', outcome: 'stopped' },
        { id: 'W1', outcome: 'stopped' },
        { id: 'W1a', outcome: 'failed', reason: 'runs on another device' },
        { id: 'W2', outcome: 'stopped' },
        { id: 'done', outcome: 'not_running' },
      ],
    },
  })
  const out = await stopTree(client, { chatId: 'L', sessions: team, includeSelf: true })
  assert.deepEqual(client.calls, [['tree', 'L', { includeSelf: true }]], 'one request, nothing per member')
  assert.equal(out.stopped, 3)
  assert.equal(out.legacy, false)
  assert.deepEqual(out.members.find((m) => m.id === 'W1a'), {
    id: 'W1a',
    title: 'Chat W1a',
    outcome: 'failed',
    reason: 'runs on another device',
  })
  assert.equal(out.members[0].title, 'Lead', 'the daemon title wins')
  assert.equal(out.members.filter(isDown).length, 4)
})

test('an older daemon stopped the workers already: each is asked once more, and the chat itself is stopped first', async () => {
  // This is the daemon in this repo before the per-member answer: the body
  // is ignored, everything alive under the chat is stopped, the count comes
  // back and the chat itself stays up. The workers it took down answer "not
  // running" to the second ask, and count as stopped.
  const client = fakeClient({ tree: { stopped: 3 }, stop: (id) => (id === 'L' ? Promise.resolve({ id }) : Promise.reject(gone(id))) })
  const out = await stopTree(client, { chatId: 'L', sessions: team, includeSelf: true })
  assert.deepEqual(client.calls.map((c) => c.slice(0, 2)), [['tree', 'L'], ['stop', 'L'], ['stop', 'W1'], ['stop', 'W2'], ['stop', 'W1a']])
  assert.equal(out.legacy, true)
  assert.deepEqual(out.members.map((m) => [m.id, m.outcome]), [
    ['L', 'stopped'],
    ['W1', 'stopped'],
    ['W2', 'stopped'],
    ['W1a', 'stopped'],
  ])
  // Without the chat itself: the workers only.
  const quiet = fakeClient({ tree: { stopped: 3 }, stop: (id) => Promise.reject(gone(id)) })
  const kept = await stopTree(quiet, { chatId: 'L', sessions: team })
  assert.deepEqual(quiet.calls.map((c) => c[0]), ['tree', 'stop', 'stop', 'stop'])
  assert.equal(kept.stopped, 3)
})

test('a count that covers every member does not vouch for one whose stop did not land', async () => {
  // The count can include a worker the list had not shown yet, so it covers
  // the known members while one of them is still running.
  const client = fakeClient({
    tree: { stopped: 3 },
    stop: (id) => (id === 'W2' ? Promise.reject(fail(500, 'The App did not exit')) : Promise.reject(gone(id))),
  })
  const out = await stopTree(client, { chatId: 'L', sessions: team })
  const by = Object.fromEntries(out.members.map((m) => [m.id, m]))
  assert.equal(by.W1.outcome, 'stopped')
  assert.equal(by.W2.outcome, 'failed')
  assert.ok(by.W2.reason)
})

test('when an older daemon stopped fewer than it was shown, each member is asked and the ones that did not stop are named', async () => {
  const client = fakeClient({
    tree: { stopped: 1 },
    stop: (id) => (id === 'W2' ? Promise.reject(fail(409, 'The chat runs on another device')) : Promise.reject(gone(id))),
  })
  const out = await stopTree(client, { chatId: 'L', sessions: team })
  assert.deepEqual(client.calls.map((c) => c.slice(0, 2)), [['tree', 'L'], ['stop', 'W1'], ['stop', 'W2'], ['stop', 'W1a']])
  const by = Object.fromEntries(out.members.map((m) => [m.id, m]))
  assert.equal(by.W1.outcome, 'not_running')
  assert.equal(by.W1a.outcome, 'not_running')
  assert.equal(by.W2.outcome, 'failed')
  assert.match(by.W2.reason, /another device/)
})

test('a device without the route gets per-member stops, roots first, and one gone member does not stop the rest', async () => {
  // The remote lead case: the stale list still shows W1a working after its
  // lead's stop took it down, so its own stop answers 404. Before, that
  // threw out of the loop and W2 was never stopped.
  const client = fakeClient({
    tree: () => Promise.reject(fail(403, 'not available to your other devices')),
    stop: (id) => (id === 'W1a' ? Promise.reject(gone(id)) : Promise.resolve({ id })),
  })
  const wide = [...team, s('W3', 'working', 'L', { spawned: 5 })]
  const out = await stopTree(client, { chatId: 'L', sessions: wide, includeSelf: true })
  const stops = client.calls.filter((c) => c[0] === 'stop').map((c) => c[1])
  assert.deepEqual(stops, ['L', 'W1', 'W2', 'W3', 'W1a'], 'the chat, then each level after the one above it')
  assert.deepEqual(out.members.map((m) => [m.id, m.outcome]), [
    ['L', 'stopped'],
    ['W1', 'stopped'],
    ['W2', 'stopped'],
    ['W3', 'stopped'],
    ['W1a', 'not_running'],
  ])
  assert.equal(out.stopped, 4)
})

test('a worker still starting that answers "not running" can still boot, so it is not called down', async () => {
  // A daemon without the team stop route has no process to stop for a worker
  // between its session record and its boot, and answers its 404. The worker
  // then boots and runs its brief, so archive and delete must leave it in
  // the list, and the outcome must name it.
  const noRoute = fakeClient({
    tree: () => Promise.reject(fail(404)),
    stop: (id) => (id === 'W2' ? Promise.reject(gone(id)) : Promise.resolve({ id })),
  })
  const out = await stopTree(noRoute, { chatId: 'L', sessions: team, includeSelf: true })
  const w2 = out.members.find((m) => m.id === 'W2')
  assert.equal(w2.outcome, 'failed')
  assert.match(w2.reason, /still starting/)
  assert.equal(isDown(w2), false)
  // The same after an older daemon's team stop whose count leaves it out,
  // while a working member that answers "not running" is still down.
  const legacy = fakeClient({ tree: { stopped: 2 }, stop: (id) => Promise.reject(gone(id)) })
  const after = await stopTree(legacy, { chatId: 'L', sessions: team })
  const by = Object.fromEntries(after.members.map((m) => [m.id, m]))
  assert.equal(by.W1.outcome, 'not_running')
  assert.equal(by.W2.outcome, 'failed')
  assert.match(by.W2.reason, /still starting/)
})

test('a worker the list showed starting is asked again before it is called still starting', async () => {
  // The list can be a poll behind: a worker it shows starting may have
  // booted and exited since, and is down; one still starting, or running by
  // now, is not. Archive all and Delete all then leave only the second.
  const ask = async (answer) => {
    const client = fakeClient({ tree: () => Promise.reject(fail(404)), stop: (id) => Promise.reject(gone(id)) })
    client.session = (id) => {
      client.calls.push(['session', id])
      return typeof answer === 'function' ? answer(id) : Promise.resolve({ id, status: answer })
    }
    const [row] = await stopEach(client, [[s('W2', 'starting', 'L')]])
    return { row, calls: client.calls }
  }
  const exited = await ask('stopped')
  assert.equal(exited.row.outcome, 'not_running', 'it booted and exited since the list was read')
  assert.ok(exited.calls.some(([step, id]) => step === 'session' && id === 'W2'))
  assert.equal((await ask('starting')).row.outcome, 'failed')
  assert.match((await ask('starting')).row.reason, /still starting/)
  assert.equal((await ask('working')).row.outcome, 'failed', 'one running by now is not down either')
  assert.equal((await ask((id) => Promise.reject(gone(id)))).row.outcome, 'not_running', 'a chat the daemon no longer has is down')
  assert.equal(
    (await ask(() => Promise.reject(Object.assign(new Error('The daemon did not answer in time'), { status: 0, code: 'timeout' })))).row.outcome,
    'failed',
    'a daemon that cannot say leaves the list\'s word standing',
  )
  // A member the list shows idle is not asked: "not running" is its answer.
  const idle = fakeClient({ stop: (id) => Promise.reject(gone(id)) })
  idle.session = () => assert.fail('only a member the list shows starting is asked again')
  const [row] = await stopEach(idle, [[s('L', 'idle')]])
  assert.equal(row.outcome, 'not_running')
})

test('a stop that did not answer is not followed by a second round, and every member says it did not answer', async () => {
  const client = fakeClient({
    tree: () => Promise.reject(Object.assign(new Error('The daemon did not answer in time'), { status: 0, code: 'timeout' })),
  })
  const out = await stopTree(client, { chatId: 'L', sessions: team, includeSelf: true })
  assert.deepEqual(client.calls.map((c) => c[0]), ['tree'], 'no per-member stops behind a stop that may still land')
  assert.equal(out.stopped, 0)
  assert.deepEqual(out.members.map((m) => m.outcome), ['failed', 'failed', 'failed', 'failed'])
  assert.match(out.members[0].reason, /no answer in time/)
  // An offline device (the mesh answers 503) is the same: unknown, not gone.
  const offline = fakeClient({ tree: () => Promise.reject(fail(503, 'Build box is offline')) })
  const away = await stopTree(offline, { chatId: 'L', sessions: team })
  assert.deepEqual(offline.calls.map((c) => c[0]), ['tree'])
  assert.ok(away.members.every((m) => m.outcome === 'failed'))
})

test('a refusal from the route itself is not a missing route: a chat the device does not run gets no second round', async () => {
  // The peer gate answers a JSON 404 ("no such chat here") for a chat that is
  // not synced and running there. Reading that as a missing route sent
  // per-member stops whose 404s then read as "not running", and archive and
  // delete acted on chats nobody had stopped. A missing route has no body.
  const refused = Object.assign(fail(404, 'no such chat here'), { body: { error: 'no such chat here' } })
  const client = fakeClient({ tree: () => Promise.reject(refused) })
  const out = await stopTree(client, { chatId: 'L', sessions: team, includeSelf: true })
  assert.deepEqual(client.calls.map((c) => c[0]), ['tree'])
  assert.ok(out.members.every((m) => m.outcome === 'failed'))
  // A bare 404 is a daemon without the route: per-member stops.
  const old = fakeClient({ tree: () => Promise.reject(fail(404)) })
  await stopTree(old, { chatId: 'L', sessions: team, includeSelf: true })
  assert.deepEqual(old.calls.map((c) => c[0]), ['tree', 'stop', 'stop', 'stop', 'stop'])
  // A 404 from the way there is neither: a paired phone whose access was
  // taken back hears it on every request, and must not read it as "gone".
  const revoked = fakeClient({ tree: () => Promise.reject(fail(404, 'This phone no longer has access. Scan a new code.')) })
  const away = await stopTree(revoked, { chatId: 'L', sessions: team, includeSelf: true })
  assert.deepEqual(revoked.calls.map((c) => c[0]), ['tree'])
  assert.ok(away.members.every((m) => m.outcome === 'failed'))
})

test('when nobody knows what stopped, a chat the list shows down is not called a failure', async () => {
  // A finished team on a machine that is offline: the stop cannot be made,
  // and the lead (already stopped) must not read as one that did not stop.
  const done = [s('L', 'stopped'), s('W', 'stopped', 'L')]
  const offline = fakeClient({ tree: () => Promise.reject(fail(503, 'Build box is offline')) })
  const out = await stopTree(offline, { chatId: 'L', sessions: done, includeSelf: true })
  assert.deepEqual(out.members, [{ id: 'L', title: 'Chat L', outcome: 'not_running' }])
  // A chat the list does not know at all is still unknown, so still a failure.
  const ghost = await stopTree(offline, { chatId: 'ghost', sessions: [], includeSelf: true })
  assert.equal(ghost.members[0].outcome, 'failed')
})

test('a stop already landing counts as stopped, and any other refusal is a failure with its reason', async () => {
  const client = fakeClient({
    stop: (id) => Promise.reject(id === 'a' ? fail(409, 'The chat is already stopping.') : fail(500, 'boom')),
  })
  const members = await stopEach(client, [[s('a', 'working')], [s('b', 'working')]])
  assert.deepEqual(members.map((m) => m.outcome), ['stopped', 'failed'])
  assert.ok(members[1].reason)
})

test('only the daemon saying it does not run a chat reads as not running', async () => {
  // A 404 with no words of the daemon's own came from the way there (a
  // revoked pairing, a missing route), so nobody knows whether it stopped.
  const client = fakeClient({
    stop: (id) => Promise.reject(id === 'a' ? gone(id) : fail(404, 'This phone no longer has access. Scan a new code.')),
  })
  const members = await stopEach(client, [[s('a', 'working'), s('b', 'working')]])
  assert.deepEqual(members.map((m) => m.outcome), ['not_running', 'failed'])
  assert.match(members[1].reason, /no longer has access/)
})

test('a chat is stopped on the daemon that runs it, and a chat run here never takes a trip to itself', () => {
  const api = { name: 'local' }
  const apiFor = (id) => ({ name: `device:${id}` })
  assert.equal(chatClient({ api, apiFor, thisDevice: 'me' }, null).name, 'local')
  assert.equal(chatClient({ api, apiFor, thisDevice: 'me' }, 'me').name, 'local')
  assert.equal(chatClient({ api, apiFor, thisDevice: 'me' }, 'box').name, 'device:box')
  assert.equal(runsElsewhere('box', null), true, 'no identity here: a synced chat is elsewhere')
  assert.equal(runsElsewhere(null, 'me'), false)
})

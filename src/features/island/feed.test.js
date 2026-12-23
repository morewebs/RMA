import assert from 'node:assert/strict'
import { test } from 'node:test'
import { createIslandFeed, summarize } from './feed.js'
import { fakeClock } from './fake-clock.js'

const session = (id, status, extra = {}) => ({ id, status, title: id, harness: 'claude', updated_at: 1, ...extra })
const settle = () => new Promise((resolve) => setImmediate(resolve))

function harness({ list = [] } = {}) {
  const clock = fakeClock()
  const state = { list, usage: 0, fetches: 0, streams: 0, closed: 0, tick: null, drop: null, devices: 0 }
  const api = {
    sessions: async () => {
      state.fetches += 1
      if (state.fail) throw new Error('refused')
      return state.list
    },
    cloud: async () => ({ device: { id: 'here' } }),
    call: async (_method, path) => {
      if (path === '/app-usage') { state.usage += 1; return { accounts: [] } }
      return { bots: [] }
    },
    cloudDevices: async () => { state.devices += 1; return { devices: [{ id: 'away', online: false }] } },
    workspaceStream: ({ onRevision, onClose }) => {
      state.streams += 1
      state.tick = onRevision
      state.drop = onClose
      return () => { state.closed += 1 }
    },
  }
  const seen = { snapshots: [], work: 0, turns: [] }
  const feed = createIslandFeed({
    ...clock,
    connect: async () => api,
    archived: () => new Set(['gone']),
    onSnapshot: (snapshot) => seen.snapshots.push(snapshot),
    onWork: () => { seen.work += 1 },
    onTurn: (turn) => seen.turns.push(turn),
  })
  return { feed, clock, state, seen, api }
}

test('ten revisions in 300 ms make one fetch and one trailing fetch', async () => {
  const h = harness()
  h.feed.start()
  await settle()
  h.clock.advance(1000)
  await settle()
  const before = h.state.fetches
  for (let i = 0; i < 10; i += 1) {
    h.state.tick(i)
    h.clock.advance(30)
    await settle()
  }
  assert.equal(h.state.fetches, before + 1)
  h.clock.advance(1000)
  await settle()
  assert.equal(h.state.fetches, before + 2)
})

test('stop closes the stream and nothing more is fetched', async () => {
  const h = harness()
  h.feed.start()
  await settle()
  h.feed.stop()
  h.state.tick(1)
  h.clock.advance(60_000)
  await settle()
  assert.deepEqual([h.state.closed, h.state.fetches], [1, 1])
})

test('a closed stream is opened again, and the island knows it is away meanwhile', async () => {
  const h = harness()
  h.feed.start()
  await settle()
  h.state.drop(new Error('gone'))
  assert.equal(h.seen.snapshots.at(-1).connected, false)
  h.clock.advance(3000)
  await settle()
  assert.equal(h.state.streams, 2)
  assert.equal(h.seen.snapshots.at(-1).connected, true)
})

test('work starting is told once, and not for what was already running', async () => {
  const h = harness({ list: [session('a', 'working'), session('b', 'idle')] })
  h.feed.start()
  await settle()
  assert.equal(h.seen.work, 0)
  h.state.list = [session('a', 'working'), session('b', 'working')]
  h.clock.advance(1000)
  h.state.tick(2)
  await settle()
  assert.equal(h.seen.work, 1)
})

test('rows: waiting first, then working; archived, offline and finished chats are left out', async () => {
  const h = harness({
    list: [
      session('run', 'working'),
      session('idle', 'idle'),
      session('ask', 'waiting'),
      session('gone', 'working'),
      session('far', 'working', { executor: 'away' }),
      session('worker', 'working', { parent: { chat: 'run' } }),
    ],
  })
  h.feed.start()
  await settle()
  await settle()
  const { rows, waiting, working } = h.seen.snapshots.at(-1)
  assert.deepEqual(rows.map((row) => row.id), ['ask', 'run'])
  assert.deepEqual([waiting, working], [1, 1])
  assert.equal(h.state.devices, 1)
})

test('other Machines are asked about every 30 s only while the island is open', async () => {
  const h = harness({ list: [session('far', 'working', { executor: 'away' })] })
  h.feed.start()
  await settle()
  await settle()
  h.clock.advance(120_000)
  await settle()
  assert.equal(h.state.devices, 1)
  h.feed.setOpen(true)
  await settle()
  for (let i = 0; i < 2; i += 1) {
    h.clock.advance(30_000)
    await settle()
  }
  assert.equal(h.state.devices, 4)
  h.feed.setOpen(false)
  h.clock.advance(60_000)
  await settle()
  assert.equal(h.state.devices, 4)
})

test('summarize keeps a title a person can read', () => {
  const { rows } = summarize([{ id: 'a', status: 'working', attention: null, title: 'Untitled chat', updatedAt: 1 }])
  assert.deepEqual(rows.map((row) => [row.title, row.waiting]), [['Untitled chat', false]])
})

test('a list that keeps failing is asked for again after 3 s, not every second', async () => {
  const h = harness()
  h.state.fail = true
  h.feed.start()
  await settle()
  assert.equal(h.state.fetches, 1)
  h.clock.advance(2999)
  await settle()
  assert.equal(h.state.fetches, 1)
  h.clock.advance(1)
  await settle()
  assert.equal(h.state.fetches, 2)
  h.state.fail = false
  h.clock.advance(3000)
  await settle()
  assert.equal(h.seen.snapshots.at(-1).connected, true)
})

test('a chat carries what the slots need, and a finish is told apart from idle', async () => {
  const h = harness({ list: [session('a', 'working', { bot_id: 'b1' })] })
  h.feed.start()
  await settle()
  assert.deepEqual(h.seen.snapshots.at(-1).chats.map((c) => [c.id, c.botId, c.status, c.badge]), [['a', 'b1', 'working', null]])
  h.state.list = [session('a', 'idle', { bot_id: 'b1', updated_at: 2 })]
  h.clock.advance(1000)
  h.state.tick(2)
  await settle()
  assert.equal(h.seen.snapshots.at(-1).chats[0].badge, 'finished')
  h.feed.seen('a')
  assert.equal(h.seen.snapshots.at(-1).chats[0].badge, null)
})

test('limits are asked for only while they are shown, every 300 s', async () => {
  const h = harness()
  h.feed.start()
  await settle()
  h.clock.advance(900_000)
  await settle()
  assert.equal(h.state.usage, 0)
  h.feed.setUsage(300)
  await settle()
  assert.equal(h.state.usage, 1)
  h.clock.advance(300_000)
  await settle()
  assert.equal(h.state.usage, 2)
  h.feed.setUsage(0)
  h.clock.advance(900_000)
  await settle()
  assert.equal(h.state.usage, 2)
})

test('a faster need reads sooner, and a fresh reading is not asked for twice', async () => {
  const h = harness()
  h.feed.start()
  await settle()
  h.feed.setUsage(60)
  await settle()
  assert.equal(h.state.usage, 1)
  h.clock.advance(10_000)
  // The card opens: 30 s from the last reading, not at once.
  h.feed.setUsage(30)
  await settle()
  assert.equal(h.state.usage, 1)
  h.clock.advance(20_000)
  await settle()
  assert.equal(h.state.usage, 2)
  h.feed.setUsage(0)
  h.feed.setUsage(60)
  await settle()
  assert.equal(h.state.usage, 2)
})

test('the finished mark goes by itself, with no news from the daemon', async () => {
  const h = harness({ list: [session('a', 'working')] })
  h.feed.start()
  await settle()
  h.state.list = [session('a', 'idle')]
  h.clock.advance(1000)
  h.state.tick(2)
  await settle()
  assert.equal(h.seen.snapshots.at(-1).chats[0].badge, 'finished')
  const fetches = h.state.fetches
  h.clock.advance(5300)
  await settle()
  assert.equal(h.seen.snapshots.at(-1).chats[0].badge, null)
  assert.equal(h.state.fetches, fetches)
})

function withOutside(rows) {
  const h = harness({ list: [session('a', 'idle')] })
  const log = { rows, lists: 0, reads: [], change: null, closed: 0 }
  h.outside = log
  Object.assign(h.api, {
    nativeChatStream: ({ onRevision }) => {
      log.change = onRevision
      onRevision(0)
      return () => { log.closed += 1 }
    },
    nativeChats: async () => { log.lists += 1; return { rows: log.rows } },
    nativeChatHistory: async (id) => { log.reads.push(id); return { items: [{ role: 'assistant', text: 'Hello' }] } },
  })
  return h
}
const outsideId = '0123456789abcdef0123456789abcdef'
const terminal = (extra) => ({ id: outsideId, app: 'claude', title: 'In a terminal', updated_at: 0, ...extra })
const run = async (h, ms) => {
  h.clock.advance(ms)
  await settle()
  await settle()
}

test('a chat in a terminal shows beside the others, wakes the island and is marked when it finishes', async () => {
  const h = withOutside([terminal({ running: false })])
  h.feed.start()
  await settle()
  await run(h, 1000)
  assert.equal(h.seen.work, 0)
  h.outside.rows = [terminal({ running: true })]
  h.outside.change(1)
  await run(h, 1000)
  assert.equal(h.seen.work, 1)
  assert.deepEqual(h.seen.snapshots.at(-1).rows.map((row) => row.id), [`native-${outsideId}`])
  h.outside.rows = [terminal({ running: false })]
  h.outside.change(2)
  await run(h, 1000)
  assert.equal(h.seen.snapshots.at(-1).chats.find((c) => c.outside).badge, 'finished')
  h.feed.stop()
  assert.equal(h.outside.closed, 1)
})

test('a burst of lines in a log is read at most once a second', async () => {
  const h = withOutside([terminal({ running: true })])
  h.feed.start()
  await settle()
  await run(h, 1000)
  const before = h.outside.lists
  for (let i = 0; i < 10; i += 1) {
    h.outside.change(i)
    await run(h, 30)
  }
  await run(h, 1000)
  assert.ok(h.outside.lists - before <= 2, String(h.outside.lists - before))
})

test('the chat in front is read from its log, and again when it grows', async () => {
  const h = withOutside([terminal({ running: true })])
  h.feed.start()
  await settle()
  await run(h, 1000)
  h.feed.watchChat(`native-${outsideId}`)
  await settle()
  assert.deepEqual(h.outside.reads, [outsideId])
  assert.equal(h.seen.turns.at(-1).items[0].text, 'Hello')
  h.outside.change(5)
  await run(h, 1000)
  assert.equal(h.outside.reads.length, 2)
})

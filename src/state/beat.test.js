import assert from 'node:assert/strict'
import test from 'node:test'
import {
  BEAT_INTERVAL_MS,
  BEAT_STREAM_INTERVAL_MS,
  MISSES_TO_BANNER,
  NOTIFY_GAP_MS,
  attachWorkspaceStream,
  classifyBeat,
  createBeatLoop,
  nextConnection,
} from './beat.js'

// The shape a beat's `run` returns: the lists answered unless named, and
// the rider calls answered too so a test only has to name the surprise.
const answered = (over = {}) => ({
  sessions: { status: 'fulfilled', value: [] },
  machines: { status: 'fulfilled', value: [] },
  mcpServers: { status: 'fulfilled', value: [] },
  automations: { status: 'fulfilled', value: [] },
  projects: { status: 'fulfilled', value: [] },
  cloud: { status: 'fulfilled', value: null },
  cloudDevices: { status: 'fulfilled', value: { devices: [] } },
  ...over,
})

// A daemon that answered nothing at all.
const silent = () => {
  const out = {}
  for (const name of ['sessions', 'machines', 'mcpServers', 'automations', 'projects', 'cloud', 'cloudDevices']) {
    out[name] = { status: 'rejected', reason: new Error('did not answer') }
  }
  return out
}

// Mocked timers fire synchronously, so the async beat needs its microtasks
// drained before the next assertion; a real macrotask is the cheapest way
// to flush them without depending on the mock's own bookkeeping.
const flush = () => new Promise((resolve) => setImmediate(resolve))

test('a beat is answered when one of the four deciding lists answered', () => {
  assert.equal(classifyBeat(answered()).answered, true)
  // A rider answering is not a daemon that can keep the banner off.
  const onlyRiders = answered({
    sessions: { status: 'rejected' },
    machines: { status: 'rejected' },
    mcpServers: { status: 'rejected' },
    automations: { status: 'rejected' },
  })
  assert.equal(classifyBeat(onlyRiders).answered, false)
  assert.deepEqual(
    classifyBeat(onlyRiders).failed,
    ['sessions', 'machines', 'mcpServers', 'automations'],
    'the failing lists are named so a route that throws every beat is visible',
  )
  assert.equal(classifyBeat(null).answered, false, 'a poll that heard nothing is not an answer')
})

test('the banner comes on the third beat with no answer, and only from connected', () => {
  // Two quiet beats are carried, the third reports the daemon gone.
  assert.deepEqual(nextConnection('connected', { answered: false, misses: 0 }), { misses: 1, state: null })
  assert.deepEqual(nextConnection('connected', { answered: false, misses: 1 }), { misses: 2, state: null })
  assert.deepEqual(nextConnection('connected', { answered: false, misses: 2 }), {
    misses: MISSES_TO_BANNER,
    state: 'error',
  })
  // An answer clears the count and revives an error connection.
  assert.deepEqual(nextConnection('connected', { answered: true, misses: 2 }), { misses: 0, state: null })
  assert.deepEqual(nextConnection('error', { answered: true, misses: 3 }), { misses: 0, state: 'connected' })
  // A first run that has not connected is not an incident, and an error
  // connection stays an error until a beat answers.
  assert.deepEqual(nextConnection('connecting', { answered: false, misses: 2 }), { misses: 3, state: null })
  assert.deepEqual(nextConnection('error', { answered: false, misses: 8 }), { misses: 9, state: null })
})

test('the first beat comes after one interval, then one per settle', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  let calls = 0
  const loop = createBeatLoop({
    run: async () => {
      calls += 1
      return answered()
    },
    onBeat: () => {},
  })
  loop.start()
  await flush()
  assert.equal(calls, 0, 'starting the loop is not a beat: the interval fires the first one')
  t.mock.timers.tick(BEAT_INTERVAL_MS)
  await flush()
  assert.equal(calls, 1)
  t.mock.timers.tick(BEAT_INTERVAL_MS - 1)
  await flush()
  assert.equal(calls, 1, 'nothing runs before the interval is up')
  t.mock.timers.tick(1)
  await flush()
  assert.equal(calls, 2)
})

test('a beat in flight is never asked again, and the next one waits for it', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  let calls = 0
  let release = null
  const loop = createBeatLoop({
    run: () => {
      calls += 1
      return new Promise((resolve) => {
        release = () => resolve(answered())
      })
    },
    onBeat: () => {},
  })
  loop.start()
  t.mock.timers.tick(BEAT_INTERVAL_MS)
  await flush()
  assert.equal(calls, 1)
  // A daemon that takes ten intervals to answer is asked once, not ten times.
  t.mock.timers.tick(BEAT_INTERVAL_MS * 10)
  await flush()
  assert.equal(calls, 1, 'a slow beat is not stacked on')
  release()
  await flush()
  t.mock.timers.tick(BEAT_INTERVAL_MS - 1)
  await flush()
  assert.equal(calls, 1, 'the interval is measured from the settle, not the start')
  t.mock.timers.tick(1)
  await flush()
  assert.equal(calls, 2)
})

test('three silent beats report the daemon gone, and the next answer revives it', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  let daemon = 'connected'
  let dead = true
  const reported = []
  const loop = createBeatLoop({
    run: async () => (dead ? silent() : answered()),
    currentConnection: () => daemon,
    onBeat: (beat) => {
      reported.push(beat.connection)
      if (beat.connection) daemon = beat.connection
    },
  })
  loop.start()
  for (let i = 0; i < MISSES_TO_BANNER; i += 1) {
    t.mock.timers.tick(BEAT_INTERVAL_MS)
    await flush()
  }
  assert.deepEqual(reported, [null, null, 'error'], 'two quiet beats are tolerated, the third is news')
  dead = false
  t.mock.timers.tick(BEAT_INTERVAL_MS)
  await flush()
  assert.equal(reported.at(-1), 'connected', 'the first answering beat heals it')
  assert.equal(loop.state().misses, 0)
})

test('a kick takes the pending beat\'s place instead of adding a second loop', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  let calls = 0
  const loop = createBeatLoop({
    run: async () => {
      calls += 1
      return answered()
    },
    onBeat: () => {},
  })
  loop.start()
  t.mock.timers.tick(BEAT_INTERVAL_MS / 2)
  loop.kick()
  await flush()
  assert.equal(calls, 1, 'the kick runs a beat now')
  t.mock.timers.tick(BEAT_INTERVAL_MS)
  await flush()
  assert.equal(calls, 2, 'one loop survives the kick, so one beat per interval, not two')
})

test('a kick while a beat is in flight does nothing', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  let calls = 0
  let release = null
  const loop = createBeatLoop({
    run: () => {
      calls += 1
      return new Promise((resolve) => {
        release = () => resolve(answered())
      })
    },
    onBeat: () => {},
  })
  loop.kick()
  await flush()
  assert.equal(calls, 1)
  loop.kick()
  await flush()
  assert.equal(calls, 1, 'the in-flight beat is left alone')
  release()
  await flush()
})

test('a poll that throws is a beat with no answer, not a crash', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  const reported = []
  const loop = createBeatLoop({
    run: async () => {
      throw new Error('the promise chain itself broke')
    },
    onBeat: (beat) => reported.push(beat),
  })
  loop.kick()
  await flush()
  assert.equal(reported.length, 1)
  assert.equal(reported[0].answered, false)
  assert.equal(reported[0].misses, 1)
})

test('stop clears the timer and nothing runs again', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  let calls = 0
  const loop = createBeatLoop({
    run: async () => {
      calls += 1
      return answered()
    },
    onBeat: () => {},
  })
  loop.start()
  t.mock.timers.tick(BEAT_INTERVAL_MS)
  await flush()
  assert.equal(calls, 1)
  loop.stop()
  assert.equal(loop.state().scheduled, false, 'the pending timer is gone')
  t.mock.timers.tick(BEAT_INTERVAL_MS * 10)
  await flush()
  assert.equal(calls, 1, 'a stopped loop is silent')
  loop.kick()
  await flush()
  assert.equal(calls, 1, 'and a kick cannot restart it')
})

test('setIntervalMs adjusts fallback cadence and notify coalesces while in flight, then waits out the gap', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  let calls = 0
  let release = null
  const loop = createBeatLoop({
    run: () => {
      calls += 1
      return new Promise((resolve) => {
        release = () => resolve(answered())
      })
    },
    onBeat: () => {},
  })
  loop.start()
  loop.setIntervalMs(BEAT_STREAM_INTERVAL_MS)
  assert.equal(loop.state().intervalMs, BEAT_STREAM_INTERVAL_MS)

  // Should not fire at the old 2.5s cadence while backed off to 15s.
  t.mock.timers.tick(BEAT_INTERVAL_MS * 2)
  await flush()
  assert.equal(calls, 0)

  // A workspace revision notification runs immediately and coalesces a second
  // notification arriving while the first beat is still in flight.
  loop.notify()
  await flush()
  assert.equal(calls, 1)
  loop.notify()
  loop.notify()
  assert.equal(calls, 1, 'still only one beat in flight')
  release()
  await flush()
  assert.equal(calls, 1, 'the follow-up waits out the gap after the settle')
  t.mock.timers.tick(NOTIFY_GAP_MS)
  await flush()
  assert.equal(calls, 2, 'and the two notifications are one beat')
  release()
  await flush()

  // Falling back to 2.5s reschedules the timer immediately.
  loop.setIntervalMs(BEAT_INTERVAL_MS)
  t.mock.timers.tick(BEAT_INTERVAL_MS)
  await flush()
  assert.equal(calls, 3)
  release()
  await flush()
  loop.stop()
})

// A fake daemon client whose workspace stream the test opens and closes by
// hand: each dial records its callbacks, and the newest one is the live one.
function fakeStreams() {
  const dials = []
  return {
    dials,
    api: {
      workspaceStream(callbacks) {
        const dial = { ...callbacks, stopped: false }
        dials.push(dial)
        return () => {
          dial.stopped = true
        }
      },
    },
  }
}

test('a workspace stream that reopens runs a beat at once, and slows the poll only after it answers', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  let calls = 0
  let daemonUp = true
  let connection = 'connected'
  const loop = createBeatLoop({
    run: async () => {
      calls += 1
      return daemonUp ? answered() : silent()
    },
    currentConnection: () => connection,
    onBeat: (beat) => {
      if (beat.connection) connection = beat.connection
    },
  })
  loop.start()
  const { api, dials } = fakeStreams()
  const detach = attachWorkspaceStream(loop, api)
  assert.equal(dials.length, 1, 'the stream is dialed once')
  dials[0].onOpen()
  await flush()

  // The daemon restarts on the same port: the stream closes, beats miss, and
  // the banner comes on.
  daemonUp = false
  dials[0].onClose(new Error('connection reset'))
  assert.equal(loop.state().intervalMs, BEAT_INTERVAL_MS, 'a closed stream polls at the normal pace')
  for (let i = 0; i < MISSES_TO_BANNER; i += 1) {
    t.mock.timers.tick(BEAT_INTERVAL_MS)
    await flush()
  }
  assert.equal(connection, 'error')

  // The daemon is back, and the stream's re-dial gets there before the next
  // beat. The changes made while it was down were never announced (a fresh
  // stream swallows its handshake), so the open itself has to catch up.
  daemonUp = true
  const before = calls
  t.mock.timers.tick(800)
  await flush()
  assert.equal(dials.length >= 2, true, 'the stream re-dialed')
  dials.at(-1).onOpen()
  await flush()
  assert.equal(calls, before + 1, 'the reopen runs a beat now, not 15 s from now')
  assert.equal(connection, 'connected', 'so the banner goes as soon as the daemon answers')
  assert.equal(loop.state().intervalMs, BEAT_STREAM_INTERVAL_MS, 'and only then does the poll slow down')
  detach()
  loop.stop()
})

test('a reopen whose catch-up beat hears nothing keeps the normal pace', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  let daemonUp = false
  const loop = createBeatLoop({
    run: async () => (daemonUp ? answered() : silent()),
    onBeat: () => {},
  })
  loop.start()
  const { api, dials } = fakeStreams()
  const detach = attachWorkspaceStream(loop, api)
  dials[0].onOpen()
  await flush()
  assert.equal(
    loop.state().intervalMs,
    BEAT_INTERVAL_MS,
    'a stream that opened while the daemon still does not answer is no reason to poll less',
  )
  daemonUp = true
  t.mock.timers.tick(BEAT_INTERVAL_MS)
  await flush()
  assert.equal(loop.state().intervalMs, BEAT_STREAM_INTERVAL_MS, 'the first beat that answers slows it')
  detach()
  loop.stop()
})

test('an older daemon without the stream is left at the normal pace, and is not dialed again', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  const loop = createBeatLoop({ run: async () => answered(), onBeat: () => {} })
  loop.start()
  const { api, dials } = fakeStreams()
  const detach = attachWorkspaceStream(loop, api)
  const missing = new Error('SSE HTTP 404')
  missing.status = 404
  dials[0].onClose(missing)
  t.mock.timers.tick(60000)
  await flush()
  assert.equal(dials.length, 1, 'no retry spam against a route that is not there')
  assert.equal(loop.state().intervalMs, BEAT_INTERVAL_MS)
  detach()
  loop.stop()
})

test('detaching stops the live stream and any re-dial that is waiting', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  const loop = createBeatLoop({ run: async () => answered(), onBeat: () => {} })
  const { api, dials } = fakeStreams()
  const detach = attachWorkspaceStream(loop, api)
  dials[0].onClose(new Error('gone'))
  detach()
  t.mock.timers.tick(60000)
  await flush()
  assert.equal(dials.length, 1, 'a waiting re-dial does not outlive the detach')
  const second = attachWorkspaceStream(loop, api)
  second()
  assert.equal(dials.at(-1).stopped, true, 'and a live stream is closed by it')
  loop.stop()
})

test('a burst of revisions is read at most once per gap, and its last change is still read', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout', 'Date'] })
  let calls = 0
  const loop = createBeatLoop({
    run: async () => {
      calls += 1
      return answered()
    },
    onBeat: () => {},
  })
  loop.start()
  loop.setIntervalMs(BEAT_STREAM_INTERVAL_MS)
  // Twenty agents at work: a structural event every 10 ms for half a second.
  for (let i = 0; i < 50; i += 1) {
    loop.notify()
    await flush()
    t.mock.timers.tick(10)
    await flush()
  }
  assert.equal(calls, 1, 'the first revision is read at once, the rest wait for the gap')
  t.mock.timers.tick(NOTIFY_GAP_MS)
  await flush()
  assert.equal(calls, 2, 'one trailing beat reads everything the burst changed')
  t.mock.timers.tick(NOTIFY_GAP_MS * 4)
  await flush()
  assert.equal(calls, 2, 'and with the burst over, the loop is back at its slow pace')
  loop.stop()
})

test('a revision after a quiet spell is read at once', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout', 'Date'] })
  let calls = 0
  const loop = createBeatLoop({
    run: async () => {
      calls += 1
      return answered()
    },
    onBeat: () => {},
  })
  loop.start()
  loop.setIntervalMs(BEAT_STREAM_INTERVAL_MS)
  loop.notify()
  await flush()
  assert.equal(calls, 1)
  t.mock.timers.tick(NOTIFY_GAP_MS + 1)
  await flush()
  loop.notify()
  await flush()
  assert.equal(calls, 2, 'no wait when the last beat is older than the gap')
  // A cadence change while a trailing beat waits does not lose it.
  loop.notify()
  loop.setIntervalMs(BEAT_INTERVAL_MS)
  t.mock.timers.tick(NOTIFY_GAP_MS)
  await flush()
  assert.equal(calls, 3, 'the trailing beat survives the cadence change')
  loop.stop()
})

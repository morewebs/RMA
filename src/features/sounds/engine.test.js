import assert from 'node:assert/strict'
import test from 'node:test'
import { MAX_CUE_BYTES } from './cues.js'
import { IDLE_MS, MAX_VOICES_PER_CUE, createSoundEngine } from './engine.js'
import { createSoundStore } from './store.js'

function fakeContext({ blocked = false } = {}) {
  const ctx = {
    state: 'suspended', sampleRate: 8000, currentTime: 0, destination: {}, blocked,
    sources: [], resumed: 0, suspended: 0, waiting: [],
    resume() {
      ctx.resumed++
      if (ctx.blocked) return new Promise((resolve) => ctx.waiting.push(resolve))
      ctx.state = 'running'
      return Promise.resolve()
    },
    suspend() { ctx.suspended++; ctx.state = 'suspended'; return Promise.resolve() },
    allow() { ctx.blocked = false; ctx.state = 'running'; ctx.waiting.splice(0).forEach((r) => r()) },
    createGain: () => ({
      gain: { value: 1, ramps: [], cancelScheduledValues() {}, setValueAtTime() {}, linearRampToValueAtTime(v, t) { this.ramps.push([v, t]) } },
      connect() {}, disconnect() {},
    }),
    createBuffer: (channels, length, rate) => ({ length, rate, copyToChannel() {} }),
    createBufferSource() {
      const source = { started: false, stopped: null, buffer: null, onended: null, connect() {},
        start() { source.started = true }, stop(at) { source.stopped = at ?? 0 } }
      ctx.sources.push(source)
      return source
    },
    decodeAudioData: async (bytes) => {
      if (new Uint8Array(bytes)[0] === 0) throw new Error('not audio')
      return { custom: true }
    },
  }
  return ctx
}

function setup(options = {}) {
  const data = new Map()
  const store = createSoundStore({ storage: { getItem: (k) => data.get(k) ?? null, setItem: (k, v) => data.set(k, v) } })
  const ctx = fakeContext(options)
  const timers = new Map()
  let clock = 0
  let ids = 0
  let made = 0
  const engine = createSoundEngine({
    store,
    createContext: () => { made++; return ctx },
    now: () => clock,
    setTimer: (fn, ms) => { timers.set(++ids, { fn, ms }); return ids },
    clearTimer: (id) => timers.delete(id),
    ...options.engine,
  })
  return { engine, store, ctx, timers, advance: (ms) => { clock += ms }, made: () => made }
}

const end = (ctx) => ctx.sources.forEach((s) => s.onended?.())

test('a cue plays, and cues overlap', async () => {
  const { engine, ctx } = setup()
  assert.equal(await engine.play('approval'), true)
  assert.equal(await engine.play('question'), true)
  assert.deepEqual(ctx.sources.map((s) => [s.started, s.stopped]), [[true, null], [true, null]])
})

test('nothing plays with sounds off, the cue off, no volume or an unknown name', async () => {
  const { engine, store, ctx, made } = setup()
  store.write({ on: false })
  assert.equal(await engine.play('approval'), false)
  assert.equal(await engine.play('approval', { preview: true }), false)
  store.write({ on: true, volume: 0 })
  assert.equal(await engine.play('approval'), false)
  store.write({ volume: 0.1 })
  store.setCue('approval', false)
  assert.equal(await engine.play('approval'), false)
  assert.equal(await engine.play('nothing'), false)
  assert.equal(made(), 0, 'no audio context for a silent console')
  assert.equal(ctx.sources.length, 0)
  assert.equal(await engine.play('approval', { preview: true }), true, 'a preview ignores the cue switch')
})

test('a fourth copy of one cue stops the oldest', async () => {
  const { engine, ctx } = setup()
  for (let i = 0; i <= MAX_VOICES_PER_CUE; i++) await engine.play('tick')
  assert.equal(MAX_VOICES_PER_CUE, 3)
  assert.deepEqual(ctx.sources.map((s) => s.stopped !== null), [true, false, false, false])
})

test('the context is suspended 1.5 s after the last cue ends', async () => {
  const { engine, ctx, timers } = setup()
  await engine.play('tick')
  await engine.play('pop')
  ctx.sources[0].onended()
  assert.equal(timers.size, 0, 'one is still playing')
  ctx.sources[1].onended()
  assert.equal(IDLE_MS, 1500)
  assert.deepEqual([...timers.values()].map((t) => t.ms), [IDLE_MS])
  await engine.play('tick')
  assert.equal(timers.size, 0, 'a new cue cancels the suspend')
  end(ctx)
  ;[...timers.values()][0].fn()
  assert.equal(ctx.suspended, 1)
  assert.equal(await engine.play('tick'), true)
  assert.equal(ctx.state, 'running')
})

test('a cue held back by the autoplay rule is dropped, not played late', async () => {
  const { engine, ctx, advance } = setup({ blocked: true })
  const early = engine.play('approval')
  advance(5000)
  ctx.allow()
  assert.equal(await early, false)
  assert.equal(ctx.sources.length, 0)
})

test('the first gesture unlocks audio once, and only when sounds are on', async () => {
  const { engine, store, ctx, made } = setup()
  const listeners = new Map()
  const target = {
    addEventListener: (type, fn) => listeners.set(type, fn),
    removeEventListener: (type) => listeners.delete(type),
  }
  engine.installUnlock(target)
  assert.deepEqual([...listeners.keys()].sort(), ['keydown', 'pointerdown', 'touchend'])
  store.write({ on: false })
  await listeners.get('pointerdown')()
  assert.equal(made(), 0)
  store.write({ on: true })
  await listeners.get('pointerdown')()
  assert.equal(ctx.state, 'running')
  assert.equal(listeners.size, 0)
})

test('the user file for a cue replaces it, and a bad one falls back', async () => {
  const files = {
    finished: new Uint8Array([1, 2]).buffer,
    failed: new Uint8Array([0]).buffer,
    pop: new ArrayBuffer(0),
    tick: new ArrayBuffer(MAX_CUE_BYTES + 1),
  }
  const asked = []
  const { engine, ctx } = setup()
  engine.setResolver(async (name) => {
    asked.push(name)
    if (name === 'blip') throw new Error('unreadable')
    return files[name] ?? null
  })
  for (const name of ['finish', 'failed', 'pop', 'tick', 'blip', 'finished']) assert.equal(await engine.play(name), true, name)
  assert.deepEqual(ctx.sources.map((s) => Boolean(s.buffer.custom)), [true, false, false, false, false, true])
  assert.deepEqual(asked, ['finished', 'failed', 'pop', 'tick', 'blip'], 'read once, by cue name')
  files.finished = null
  engine.reload()
  await engine.play('finished')
  assert.equal(ctx.sources.at(-1).buffer.custom, undefined)
})

test('turning sound back on plays the unmuted cue; turning it off plays none', async () => {
  const { engine, store, ctx } = setup()
  assert.equal(await engine.toggle(), false)
  assert.equal(store.read().on, false)
  assert.equal(ctx.sources.length, 0)
  assert.equal(await engine.toggle(), true)
  assert.equal(ctx.sources.length, 1)
})

test('a long cue can be faded out', async () => {
  const { engine, ctx } = setup()
  await engine.play('companion-greeting')
  engine.fadeOut('companion-greeting', 0.25)
  assert.equal(ctx.sources[0].stopped, 0.25)
  engine.fadeOut('nothing', 1)
})

test('a console with no audio stays silent', async () => {
  const { engine } = setup({ engine: { createContext: null } })
  assert.equal(await engine.play('approval'), false)
  await engine.unlock()
})

test('the engine knows whether audio has ever been let through', async () => {
  const { engine } = setup({ blocked: true })
  assert.equal(engine.primed(), false)
  const open = setup()
  await open.engine.unlock()
  assert.equal(open.engine.primed(), true)
})

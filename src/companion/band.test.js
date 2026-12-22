import assert from 'node:assert/strict'
import test from 'node:test'
import { MARK_COLORS } from '../brand-mark.js'
import {
  BANDS, createVoice, createWalker, glowBreath, particleCount, placeWalker, pokeHit, seedParticles, stepParticle,
  stepWalker,
} from './band.js'
import { STATES } from './states.js'

const sequence = (...values) => () => values.shift() ?? 0

test('the particle count follows the area between 24 and 90', () => {
  assert.equal(particleCount(100, 88), 24)
  assert.equal(particleCount(1300, 88), 44)
  assert.equal(particleCount(5000, 88), 90)
  assert.equal(seedParticles(100, 88).length, 24)
})

const still = () => ({ x: 100, y: 40, vx: 0, vy: 0, r: 1, depth: 1, phase: 0, white: false })

test('the pointer pushes within 140 px and brightens within 200', () => {
  const room = { w: 1000, h: 88, strength: 1 }
  const near = still()
  stepParticle(near, 0.1, { ...room, pointer: { x: 30, y: 40 } })
  assert.equal(near.x, 104.5)
  const far = still()
  const lit = stepParticle(far, 0.1, { ...room, pointer: { x: 250, y: 40 } })
  assert.equal(far.x, 100)
  assert.ok(lit.alpha > stepParticle(still(), 0.1, room).alpha)
  assert.equal(stepParticle(still(), 0.1, { ...room, pointer: { x: 301, y: 40 } }).r, 1)
})

test('particles wrap at the edges, and a voice lifts them', () => {
  const p = { ...still(), y: -3.9, vy: -8 }
  stepParticle(p, 0.1, { w: 300, h: 88 })
  assert.equal(p.y, 92)
  const a = { ...still(), vy: -2 }
  const b = { ...still(), vy: -2 }
  stepParticle(a, 0.1, { w: 300, h: 88 })
  stepParticle(b, 0.1, { w: 300, h: 88, voice: 1 })
  assert.ok(b.y < a.y)
  assert.ok(glowBreath(0, 1) > glowBreath(0, 0))
})

test('a walker pauses, walks at 28 px a second with a small hop, and lands', () => {
  const walker = createWalker({ size: 50, start: 0 }, sequence(0, 1))
  placeWalker(walker, 0, 350)
  assert.equal(walker.x, 25)
  walker.pause = 0.05
  stepWalker(walker, 0.1, 0, 350, sequence(1, 0))
  assert.equal(walker.target, 325)
  assert.equal(walker.pause, 1.5)
  stepWalker(walker, 0.1, 0, 350)
  assert.ok(Math.abs(walker.x - 27.8) < 1e-9)
  assert.ok(walker.hop === 0 || walker.hopV !== 0)
  let landed = false
  for (let i = 0; i < 20; i++) landed ||= Boolean(stepWalker(walker, 1 / 60, 0, 350).landed)
  assert.equal(landed, true)
})

test('every 4 to 10 s it hops, shows an emote, waves or does nothing', () => {
  const at = (roll, pick = 0) => {
    const walker = createWalker({ size: 50, start: 0, roams: false }, () => 0.5)
    walker.nextEvent = 0
    const did = stepWalker(walker, 0.01, 0, 350, sequence(0, roll, pick))
    assert.equal(walker.nextEvent, 4)
    return { did, walker }
  }
  assert.ok(at(0.2).walker.hopV > 150)
  assert.deepEqual(at(0.5, 0.99).did, { emote: 'surprised' })
  assert.deepEqual(at(0.7).did, { wave: true })
  assert.deepEqual(at(0.9).did, {})
})

test('a click within 0.4 of its size pokes it', () => {
  const walker = { x: 100, spec: { size: 50 } }
  assert.equal(pokeHit(walker, 119), true)
  assert.equal(pokeHit(walker, 121), false)
})

test('the voice rises, then fades once nothing feeds it', () => {
  let now = 0
  const voice = createVoice(() => now)
  voice.set(2)
  assert.equal(voice.step(1), 1)
  now = 300
  assert.equal(voice.step(1), 0)
})

test('every band uses mark colours and known states', () => {
  for (const { color, cast } of Object.values(BANDS)) {
    for (const c of [color, ...cast.map((x) => x.color)]) assert.ok(MARK_COLORS[c], c)
    for (const { state = 'idle' } of cast) assert.ok(STATES[state], state)
  }
})

import assert from 'node:assert/strict'
import test from 'node:test'
import { danceTransform } from './dance.js'
import { CompanionEngine } from './engine.js'
import { STATE_IDS, STATES } from './states.js'

// A seeded generator, so a run is the same every time.
function seeded(seed = 7) {
  let a = seed
  return () => {
    a = (a * 48271) % 2147483647
    return a / 2147483647
  }
}

function rig(options = {}) {
  let t = 100
  const cues = []
  const engine = new CompanionEngine({ clock: () => t, random: seeded(), cue: (name) => cues.push(name), ...options })
  const run = (seconds, step = 0.01) => {
    const steps = Math.round(seconds / step)
    for (let i = 0; i < steps; i++) {
      t += step
      engine.update(step)
    }
  }
  return { engine, run, cues, now: () => t, jump: (s) => { t += s } }
}

test('every state has the table row it needs', () => {
  assert.deepEqual(STATE_IDS, ['idle', 'running', 'thinking', 'searching', 'approval', 'question', 'failed', 'finished', 'limited', 'asleep', 'dizzy'])
  assert.equal(STATES.approval.badge, 'bang')
  assert.equal(STATES.asleep.breathes && STATES.asleep.zz, true)
  assert.equal(STATES.thinking.look[0], 0.55)
})

test('blinks come every 2.2 to 5.4 s, some doubled, never asleep or dizzy', () => {
  const { engine, jump, now } = rig()
  let doubled = 0
  for (let i = 0; i < 1000; i++) {
    jump(Math.max(0, engine.nextBlink - now()) + 0.001)
    engine.timeline = []
    engine.update(0.001)
    const gap = engine.nextBlink - now()
    assert.ok(gap >= 2.199 && gap <= 5.401, `gap ${gap}`)
    if (engine.timeline.length) doubled++
  }
  assert.ok(doubled > 170 && doubled < 270, `doubled ${doubled}`)
  for (const state of ['asleep', 'dizzy']) {
    const r = rig()
    r.engine.setState(state)
    r.run(2)
    r.engine.tweens.clear()
    r.engine.locks.clear()
    r.jump(10)
    r.engine.update(0.001)
    assert.equal(r.engine.tweens.has('open'), false, state)
  }
})

test('finishing rolls once over 950 ms and sparks at 500 ms; a repeat does nothing', () => {
  const { engine, run } = rig()
  engine.setState('finished')
  assert.equal(engine.tweens.get('roll').keys[0][1], 950)
  run(0.45)
  assert.equal(engine.particles.length, 0)
  run(0.1)
  assert.equal(engine.particles.filter((p) => p.type === 'spark').length, 5)
  run(0.6)
  assert.equal(engine.roll, 0)
  engine.setState('finished')
  assert.equal(engine.tweens.has('roll'), false)
})

test('the badge shrinks, swaps after 100 ms and grows; a later change wins', () => {
  const { engine, run } = rig()
  engine.setState('running')
  run(0.05)
  assert.equal(engine.badge, null)
  engine.setState('question')
  run(0.11)
  assert.equal(engine.badge.kind, 'question')
  run(0.3)
  assert.equal(engine.badgeS, 1)
})

test('the update arrow sits only over idle or asleep', () => {
  const { engine, run } = rig()
  engine.setUpdateHint(true)
  run(0.4)
  assert.equal(engine.badge.kind, 'arrow')
  engine.setState('running')
  run(0.4)
  assert.equal(engine.badge.kind, 'dots')
})

test('three pokes inside 1.7 s make it dizzy, once', () => {
  const { engine, run, cues } = rig()
  let dizzy = 0
  engine.onDizzy = () => dizzy++
  engine.poke()
  assert.equal(engine.eyeOverride, 'line')
  run(0.1)
  assert.deepEqual(cues, ['companion-poke', 'companion-annoyed'])
  engine.poke()
  run(0.3)
  engine.poke()
  assert.equal(dizzy, 1)

  const slow = rig()
  slow.engine.onDizzy = () => assert.fail('not dizzy')
  slow.engine.poke()
  slow.engine.poke()
  slow.run(1.8)
  slow.engine.poke()

  const already = rig()
  already.engine.setState('dizzy')
  already.engine.poke()
  assert.deepEqual(already.cues, [])
})

test('only a sleeping companion breathes; a mini always does', () => {
  const awake = rig()
  awake.run(1)
  assert.equal(awake.engine.tgSy, 1)
  const asleep = rig()
  asleep.engine.setState('asleep')
  asleep.run(1)
  assert.notEqual(asleep.engine.tgSy, 1)
  const mini = rig({ mini: true })
  mini.run(1)
  assert.notEqual(mini.engine.tgSy, 1)
})

test('busy is false for a settled idle companion and true while it sleeps', () => {
  const idle = rig()
  idle.engine.nextBlink = Number.POSITIVE_INFINITY
  idle.run(3)
  assert.equal(idle.engine.busy, false)
  idle.engine.setState('running')
  idle.run(5)
  idle.engine.setState('idle')
  idle.run(5)
  assert.equal(idle.engine.busy, false)
  idle.engine.setState('asleep')
  idle.run(3)
  assert.equal(idle.engine.busy, true)
})

test('the dance fades in over 0.3 s, out over 0.5 s, on a 112 BPM bounce', () => {
  const { engine, run } = rig()
  engine.setDancing(true)
  run(0.15)
  assert.ok(Math.abs(engine.dancingLevel - 0.5) < 0.04)
  run(0.2)
  assert.equal(engine.dancingLevel, 1)
  engine.setDancing(false)
  run(0.25)
  assert.ok(Math.abs(engine.dancingLevel - 0.5) < 0.04)
  run(0.3)
  assert.equal(engine.dancingLevel, 0)
  assert.deepEqual(danceTransform(0, 1, 10), { dx: 0, dy: -0, rotate: 0, sx: 1.045, sy: 0.94 })
  const half = danceTransform(0.5 * 60 / 112, 1, 10)
  assert.ok(Math.abs(half.dx - 0.8) < 1e-9 && Math.abs(half.dy + 2) < 1e-9 && Math.abs(half.sx - 1) < 1e-9)
})

test('a look leaves in 180 ms, the next enters in 350 ms with a squash', () => {
  const { engine, run } = rig()
  engine.setLook({ id: 'a' }, false)
  assert.equal(engine.lookPresence, 1)
  engine.setLook({ id: 'b' })
  assert.equal(engine.tweens.get('lookPresence').keys[0][1], 180)
  run(0.19)
  assert.equal(engine.look.id, 'b')
  assert.equal(engine.tweens.get('lookPresence').keys[0][1], 350)
  run(0.36)
  assert.ok(engine.tweens.has('sy'))
  engine.setLook(null, false)
  assert.equal(engine.look, null)
})

test('the wave raises its arc, then lowers it; a poke interrupts it', () => {
  const { engine, run, cues } = rig()
  engine.greet()
  run(0.6)
  assert.equal(engine.wave, 1)
  assert.deepEqual(cues, ['companion-greeting'])
  run(1.3)
  assert.equal(engine.wave, 0)
  engine.greet()
  run(0.6)
  engine.poke()
  run(0.2)
  assert.equal(engine.wave, 0)
})

test('reduced motion lands every tween at once and draws no particles', () => {
  const { engine, run } = rig()
  engine.setReduced(true)
  engine.setState('approval')
  assert.equal(engine.badge.kind, 'bang')
  assert.equal(engine.badgeS, 1)
  engine.triggerEmote('love')
  assert.equal(engine.particles.length, 0)
  engine.anim('oy', [[-0.3, 140, (t) => t], [0, 380, (t) => t]])
  assert.equal(engine.oy, 0)
  engine.setState('finished')
  run(2)
  assert.equal(engine.particles.length, 0)
  assert.equal(engine.roll, 0)
  assert.equal(engine.busy, false)
  assert.equal(engine.nextEventIn(), null)
})

test('emotes hold their eyes for their length', () => {
  const { engine, run } = rig()
  engine.triggerEmote('proud')
  assert.equal(engine.eyeOverride, 'spark')
  assert.equal(engine.tweens.get('tilt').keys[1][1], 1300)
  run(1.9)
  assert.equal(engine.eyeOverride, null)
  assert.equal(engine.tilt < 0.01, true)
})

test('reduced motion lands the state colour and badge without waiting for a frame', () => {
  const { engine } = rig()
  engine.setState('asleep', true)
  engine.setState('running')
  engine.setReduced(true)
  assert.equal(engine.mix, 1)
  assert.equal(engine.badge?.kind, 'dots')
  assert.equal(engine.badgeS, 1)
})

test('reduced motion still asks for the frame that ends an emote', () => {
  const { engine } = rig()
  engine.setReduced(true)
  let woken = 0
  engine.onWake = () => { woken++ }
  engine.triggerEmote('wink', 1.8)
  assert.ok(woken > 0)
  assert.ok(Math.abs(engine.nextEventIn() - 1.8) < 1e-9)
})

test('a dance comes back when reduced motion is switched off', () => {
  const { engine } = rig()
  engine.setDancing(true)
  engine.setReduced(true)
  assert.equal(engine.isDancing, false)
  engine.setReduced(false)
  assert.equal(engine.isDancing, true)
})

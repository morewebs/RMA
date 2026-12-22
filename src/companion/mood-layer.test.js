import assert from 'node:assert/strict'
import test from 'node:test'
import { drawCompanion } from './draw.js'
import { CompanionEngine } from './engine.js'
import { fakeContext } from './fake-context.js'
import { CALM, MAX_DROPS, MoodLayer } from './mood-layer.js'
import { createPalette } from './palette.js'

function rig(target, state = 'idle') {
  let t = 100
  const engine = new CompanionEngine({ clock: () => t, random: () => 0.5 })
  const layer = new MoodLayer({ random: () => 0.5 })
  layer.target = { ...CALM, ...target }
  engine.moodLayer = layer
  engine.setState(state)
  const run = (seconds, step = 0.02) => {
    for (let i = 0; i < Math.round(seconds / step); i++) {
      t += step
      engine.update(step)
    }
  }
  return { engine, layer, run }
}

test('busy, hot and full show only while nothing is asked; tired only at rest', () => {
  const all = { busy: 1, hot: 1, full: 1, tired: 1 }
  for (const [state, shows, rests] of [['idle', true, true], ['running', true, false], ['approval', false, false]]) {
    const { layer, run } = rig(all, state)
    run(5)
    assert.equal(layer.busyLevel > 0.9, shows, state)
    assert.equal(layer.tired > 0.9, rests, state)
  }
})

test('a loaded computer sweats in bursts, never past the cap', () => {
  const { layer, run, engine } = rig({ busy: 1 })
  run(6)
  assert.ok(layer.drops.length >= 3 && layer.drops.length <= MAX_DROPS)
  for (let i = 0; i < 100; i++) layer.throwDrop(0)
  assert.equal(layer.drops.length, MAX_DROPS)
  const ctx = fakeContext()
  layer.drops = [{ x: 1, y: 0, vx: 1, vy: -1, born: engine.clock() - 0.1, size: 0.2 }]
  drawCompanion(ctx, engine, { width: 100, height: 100, palette: createPalette() })
  assert.ok(ctx.calls.some((c) => c.name === 'quadraticCurveTo'))
})

test('tired eyes, and the first yawn deadline only arms', () => {
  const { engine, layer, run } = rig({ tired: 1 })
  let yawns = 0
  engine.triggerEmote = (name) => { if (name === 'yawn') yawns++ }
  run(10)
  assert.equal(engine.eyeOverride, 'tired')
  assert.equal(yawns, 0)
  assert.ok(layer.nextYawn > 0)
  run(31)
  assert.equal(yawns, 1)
})

test('asleep from a flat battery closes the eyes; reduced motion keeps the face only', () => {
  const asleep = rig({ asleep: true })
  asleep.run(2)
  assert.equal(asleep.engine.eyeOverride, 'closed')
  const still = rig({ busy: 1, tired: 1 })
  still.engine.setReduced(true)
  still.run(1)
  assert.equal(still.engine.eyeOverride, 'tired')
  assert.deepEqual([still.layer.drops.length, still.layer.offset.x], [0, 0])
})

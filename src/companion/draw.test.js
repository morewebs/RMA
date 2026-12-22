import assert from 'node:assert/strict'
import test from 'node:test'
import { drawCompanion, eyePlace, ringPoint } from './draw.js'
import { CompanionEngine } from './engine.js'
import { count, fakeContext } from './fake-context.js'
import { createPalette } from './palette.js'

const engine = (options) => new CompanionEngine({ clock: () => 10, random: () => 0.5, ...options })
const draw = (e, extra) => {
  const ctx = fakeContext()
  drawCompanion(ctx, e, { width: 100, height: 100, palette: createPalette(), ...extra })
  return ctx
}

test('the ring is the mark five arcs and, with no badge, its three dots', () => {
  const ctx = draw(engine())
  // Each arc is a 13 point line; two eyes add a stroke each.
  assert.equal(count(ctx, 'stroke'), 1 + 5 + 2)
  const dots = ctx.calls.filter((c) => c.name === 'arc' && c.args[2] < 6)
  assert.equal(dots.length, 3)
})

test('each badge kind has its own geometry', () => {
  for (const [kind, discs, text] of [['bang', 2, '!'], ['question', 2, '?'], ['dot', 2, null], ['dots', 3, null]]) {
    const e = engine()
    e.badge = { kind, state: 'running' }
    e.badgeS = 1
    const ctx = draw(e)
    assert.equal(count(ctx, 'arc'), discs, kind)
    if (text) assert.equal(ctx.calls.find((c) => c.name === 'fillText').args[0], text)
  }
})

test('eyes turned away are not drawn', () => {
  const e = engine()
  assert.ok(eyePlace(e, 1, 30))
  e.yaw = Math.PI
  assert.equal(eyePlace(e, 1, 30), null)
  assert.equal(eyePlace(e, -1, 30), null)
})

test('the core goes down first, the badge after the body, particles last', () => {
  const e = engine()
  e.badge = { kind: 'bang', state: 'approval' }
  e.badgeS = 1
  e.emit('z', 1)
  e.particles[0].age = 0.5
  const names = draw(e).calls.map((c) => c.name)
  assert.ok(names.indexOf('fill') < names.indexOf('stroke'))
  const texts = draw(e).calls.filter((c) => c.name === 'fillText').map((c) => c.args[0])
  assert.deepEqual(texts, ['!', 'z'])
})

test('the ring straightens into a box as the slot opens', () => {
  const [x, y] = ringPoint(Math.PI / 4, 10, 0)
  const [bx, by] = ringPoint(Math.PI / 4, 10, 1)
  assert.ok(bx > x && by > y)
  assert.deepEqual(ringPoint(0, 10, 1), [10, 0])
})

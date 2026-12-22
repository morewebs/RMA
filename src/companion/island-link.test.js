import assert from 'node:assert/strict'
import test from 'node:test'
import { createPointerLink, followPageCursor, gaze } from './island-link.js'
import { fakeTimers } from './timers.js'

function rig(extra = {}) {
  const time = fakeTimers()
  const said = []
  const engine = {
    tgEs: 1,
    onDizzy: null,
    blink: () => said.push('blink'),
    triggerEmote: (name) => said.push(`emote:${name}`),
    setState: (name) => said.push(`state:${name}`),
    lookAt: (x, y) => said.push(['look', x, y]),
    poke: () => said.push('poke'),
  }
  const link = createPointerLink({
    engine, cue: (name) => said.push(name), clock: time.clock, setTimer: time.setTimer, clearTimer: time.clearTimer, ...extra,
  })
  return { time, said, engine, link }
}
test('leaving restarts frames so the eyes can shrink back', () => {
  let woken = 0
  const { engine, link } = rig()
  engine.onWake = () => { woken++ }
  link.hover(0, 0)
  link.leave()
  assert.equal(engine.tgEs, 1)
  assert.ok(woken > 0)
})

const loves = (said) => said.filter((s) => s === 'emote:love').length

test('hovering wins a heart after 1900 ms, at most once per 6 s', () => {
  const { time, said, engine, link } = rig()
  link.hover(0, 0)
  assert.equal(engine.tgEs, 1.08)
  time.advance(1899)
  assert.equal(loves(said), 0)
  time.advance(1)
  assert.equal(loves(said), 1)
  link.leave()
  assert.equal(engine.tgEs, 1)
  time.advance(5999)
  link.hover(0, 0)
  time.advance(5000)
  assert.equal(loves(said), 1)
  link.leave()
  link.hover(0, 0)
  time.advance(1900)
  assert.equal(loves(said), 2)
})

test('moving more than 40 px arms the timer again', () => {
  const { time, said, link } = rig()
  link.hover(0, 0)
  time.advance(1500)
  link.hover(30, 0)
  time.advance(400)
  assert.equal(loves(said), 1)

  const far = rig()
  far.link.hover(0, 0)
  far.time.advance(1500)
  far.link.hover(41, 0)
  far.time.advance(1899)
  assert.equal(loves(far.said), 0)
  far.time.advance(1)
  assert.equal(loves(far.said), 1)
})

test('dizzy overrides for 3.3 s, then restores the state and the view', () => {
  for (const [from, back] of [['settings', 'settings'], ['dizzy', 'overview']]) {
    const views = []
    const { time, said, engine, link } = rig({
      view: () => from, onView: (v) => views.push(v), onRestore: (v) => views.push(v), restState: () => 'running',
    })
    engine.onDizzy()
    assert.equal(link.override, 'dizzy')
    link.hover(0, 0)
    time.advance(3299)
    assert.equal(link.override, 'dizzy')
    time.advance(1)
    assert.equal(link.override, null)
    assert.deepEqual(views, ['dizzy', back])
    assert.deepEqual(said, ['state:dizzy', 'companion-dizzy', 'state:running', 'emote:happy'])
  }
})

test('a resting companion blinks 55 % of the time, else glances, every 2.5 to 6 s', () => {
  const draws = [0, 0.1, 0.5, 0.9, 0.25, 0.75, 1]
  const { time, said, link } = rig({ random: () => draws.shift() ?? 0 })
  link.closedLife.start()
  time.advance(2500)
  assert.deepEqual(said, ['blink'])
  time.advance(4250)
  assert.equal(said[1][0], 'look')
  assert.ok(Math.abs(said[1][1] + 0.4) < 1e-9 && Math.abs(said[1][2] - 0.15) < 1e-9)
  link.closedLife.stop()
  assert.equal(time.size, 0)
})

test('the eyes follow the pointer on a tanh curve', () => {
  assert.deepEqual(gaze(0, 0), { x: 0, y: 0 })
  assert.equal(gaze(260, -200).x, Math.tanh(1))
  assert.equal(gaze(260, -200).y, Math.tanh(1))
})

test('the page fallback follows pointer events and lets go when removed', () => {
  const handlers = {}
  const target = {
    addEventListener: (name, fn) => { handlers[name] = fn },
    removeEventListener: (name) => { delete handlers[name] },
  }
  const looks = []
  const stop = followPageCursor({ lookAt: (x, y) => looks.push([x, y]) }, () => ({ left: 0, top: 0, width: 100, height: 100 }), target)
  handlers.pointermove({ clientX: 310, clientY: 50 })
  assert.equal(looks[0][0], Math.tanh(1))
  stop()
  assert.equal(handlers.pointermove, undefined)
  assert.deepEqual(looks.at(-1), [0, 0])
})

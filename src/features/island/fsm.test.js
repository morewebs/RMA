import assert from 'node:assert/strict'
import { test } from 'node:test'
import { IslandStateMachine } from './fsm.js'
import { fakeClock } from './fake-clock.js'

function machine(setup = {}) {
  const clock = fakeClock()
  const fsm = new IslandStateMachine(clock)
  Object.assign(fsm, setup)
  const moves = []
  fsm.onTransition = (from, to) => moves.push(`${from}>${to}`)
  return { fsm, clock, moves }
}
const open = (m) => { m.fsm.pointerEntered(); m.fsm.click() }

test('the pointer peeks a folded island and leaving folds it after the fold-away delay', () => {
  const m = machine()
  m.fsm.pointerEntered()
  assert.equal(m.fsm.state, 'compact')
  m.fsm.pointerLeft()
  m.clock.advance(179_999)
  assert.equal(m.fsm.state, 'compact')
  m.clock.advance(1)
  assert.equal(m.fsm.state, 'folded')
})

test('coming back clears the fold-away', () => {
  const m = machine()
  m.fsm.pointerEntered()
  m.fsm.pointerLeft()
  m.fsm.pointerEntered()
  m.clock.advance(600_000)
  assert.equal(m.fsm.state, 'compact')
})

test('a click opens only the compact island', () => {
  const m = machine()
  m.fsm.click()
  assert.equal(m.fsm.state, 'folded')
  open(m)
  assert.equal(m.fsm.state, 'open')
  m.fsm.click()
  assert.deepEqual(m.moves, ['folded>compact', 'compact>open'])
})

test('the open island folds 15 s after the pointer leaves, and coming back stops it', () => {
  const m = machine()
  open(m)
  m.fsm.pointerLeft()
  assert.equal(m.fsm.autoFoldDueAt, 15_000)
  m.clock.advance(10_000)
  m.fsm.pointerEntered()
  assert.equal(m.fsm.autoFoldDueAt, null)
  m.clock.advance(60_000)
  assert.equal(m.fsm.state, 'open')
  m.fsm.pointerLeft()
  m.clock.advance(15_000)
  assert.equal(m.fsm.state, 'compact')
  assert.equal(m.fsm.autoFoldDueAt, null)
})

test('changing a delay during its countdown starts it again with the new one', () => {
  const m = machine()
  open(m)
  m.fsm.pointerLeft()
  m.clock.advance(10_000)
  m.fsm.autoFoldSeconds = 30
  assert.equal(m.fsm.autoFoldDueAt, 40_000)
  m.clock.advance(30_000)
  assert.equal(m.fsm.state, 'compact')
  m.fsm.pointerLeft()
  m.clock.advance(100_000)
  m.fsm.foldAwaySeconds = 60
  m.clock.advance(59_999)
  assert.equal(m.fsm.state, 'compact')
  m.clock.advance(1)
  assert.equal(m.fsm.state, 'folded')
})

test('reveal works only from folded and then folds away', () => {
  const m = machine()
  m.fsm.reveal()
  assert.equal(m.fsm.state, 'compact')
  m.clock.advance(180_000)
  assert.equal(m.fsm.state, 'folded')
  open(m)
  m.fsm.reveal()
  assert.equal(m.fsm.state, 'open')
})

test('open on hover waits half a second, only when on and not pinned', () => {
  for (const [setup, expected] of [[{}, 'compact'], [{ openOnHover: true }, 'open'], [{ openOnHover: true, pinned: true }, 'compact']]) {
    const m = machine(setup)
    m.fsm.pointerEntered()
    m.clock.advance(499)
    assert.equal(m.fsm.state, 'compact')
    m.clock.advance(1)
    assert.equal(m.fsm.state, expected)
  }
})

test('leaving before the half second cancels the hover open', () => {
  const m = machine({ openOnHover: true })
  m.fsm.pointerEntered()
  m.clock.advance(300)
  m.fsm.pointerLeft()
  m.clock.advance(1000)
  assert.equal(m.fsm.state, 'compact')
})

test('a hover-opened island folds 0.6 s after leaving, until it is clicked', () => {
  const quick = machine({ openOnHover: true })
  quick.fsm.pointerEntered()
  quick.clock.advance(500)
  assert.equal(quick.fsm.openedByHover, true)
  quick.fsm.pointerLeft()
  quick.clock.advance(600)
  assert.equal(quick.fsm.state, 'compact')

  const used = machine({ openOnHover: true })
  used.fsm.pointerEntered()
  used.clock.advance(500)
  used.fsm.pointerLeft()
  used.fsm.userInteracted()
  used.clock.advance(600)
  assert.equal(used.fsm.state, 'open')
  used.clock.advance(14_400)
  assert.equal(used.fsm.state, 'compact')
})

test('pinned blocks both fold timers', () => {
  const m = machine({ pinned: true })
  open(m)
  m.fsm.pointerLeft()
  m.clock.advance(600_000)
  assert.equal(m.fsm.state, 'open')
  m.fsm.forceCompact()
  m.fsm.pointerLeft()
  m.clock.advance(600_000)
  assert.equal(m.fsm.state, 'compact')
})

test('force inputs cancel timers and clear the hover mark', () => {
  const m = machine()
  m.fsm.forceOpen()
  assert.equal(m.fsm.state, 'open')
  m.fsm.forceFolded()
  assert.equal(m.fsm.state, 'folded')
  m.clock.advance(600_000)
  assert.deepEqual(m.moves, ['folded>open', 'open>folded'])
})

test('the greeting folds 0.6 s after it completes, 10 s while hovered, at once on leave', () => {
  const done = machine()
  done.fsm.launch()
  done.fsm.greetComplete()
  done.clock.advance(600)
  assert.equal(done.fsm.state, 'compact')

  const hovered = machine()
  hovered.fsm.launch()
  hovered.fsm.pointerEntered()
  hovered.fsm.greetComplete()
  hovered.clock.advance(9_999)
  assert.equal(hovered.fsm.state, 'greeting')
  hovered.clock.advance(1)
  assert.equal(hovered.fsm.state, 'compact')

  const left = machine()
  left.fsm.launch()
  left.fsm.pointerLeft()
  assert.equal(left.fsm.state, 'compact')
})

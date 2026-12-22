import assert from 'node:assert/strict'
import test from 'node:test'
import { Greeting, greetingPose } from './greeting.js'

function rig() {
  let t = 10
  const said = []
  const greeting = new Greeting({ clock: () => t, cue: (n) => said.push(n), fade: (n, s) => said.push([n, s]) })
  let completed = 0
  greeting.onComplete = () => completed++
  greeting.start()
  return { greeting, said, at: (s) => { t = 10 + s; return greeting.step() }, completed: () => completed }
}

test('nothing shows before 0.2 s, and it waves while standing aside', () => {
  assert.equal(greetingPose(0.19).scale, 0)
  assert.ok(greetingPose(2).wave > 0.9)
  assert.ok(greetingPose(2).x < 300)
  assert.equal(greetingPose(4.6).x, 320)
  assert.equal(greetingPose(4.6).tint, 1)
})

test('it completes exactly once at 4.65 s', () => {
  const { at, completed, said } = rig()
  at(4.64)
  assert.equal(completed(), 0)
  at(4.65)
  at(5)
  assert.equal(completed(), 1)
  assert.deepEqual(said, ['companion-greeting'])
})

test('an interrupt folds the card, then completes, fading the cue', () => {
  const { greeting, at, completed, said } = rig()
  at(1)
  greeting.interrupt()
  at(1.33)
  assert.equal(completed(), 0)
  assert.ok(at(1.34).card < 1e-6)
  assert.equal(completed(), 1)
  assert.deepEqual(said[1], ['companion-greeting', 0.25])
})

test('a hover does not disturb a greeting that was not folding', () => {
  const { greeting, at, completed } = rig()
  at(2)
  greeting.hover()
  at(4.65)
  assert.equal(completed(), 1)
})

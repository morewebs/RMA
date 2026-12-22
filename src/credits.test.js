import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'
import { createClickCounter, creditCards, insideInset, modalHost } from './credits.js'

const presses = (times) => {
  const counter = createClickCounter()
  return times.map((at) => counter.press(at, true))
}

test('the seventh click within four seconds opens', () => {
  assert.deepEqual(presses([0, 500, 1000, 1500, 2000, 2500, 4000]), [false, false, false, false, false, false, true])
  assert.ok(!presses([0, 700, 1400, 2100, 2800, 3500, 4100]).includes(true))
})

test('the window rolls, so a slow first click does not spoil the next seven', () => {
  assert.equal(presses([0, 4100, 4200, 4300, 4400, 4500, 4600, 4700]).at(-1), true)
})

test('a click outside starts the count again', () => {
  const counter = createClickCounter()
  for (let i = 0; i < 6; i += 1) counter.press(i, true)
  assert.equal(counter.press(7, false), false)
  assert.equal(counter.count(), 0)
  assert.equal(counter.press(8, true), false)
})

test('only clicks eight pixels inside the box count', () => {
  const rect = { left: 0, top: 0, right: 40, bottom: 30 }
  assert.equal(insideInset(8, 8, rect), true)
  assert.equal(insideInset(7, 15, rect), false)
  assert.equal(insideInset(20, 23, rect), false)
})

test('people only, no bots, the founder first and the reader last', () => {
  const cards = creditCards([
    { login: 'ada', type: 'User' },
    { login: 'renovate[bot]', type: 'User' },
    { login: 'ci', type: 'Bot' },
    { login: 'moreweb', type: 'User' },
    { login: 'claude', type: 'User' },
  ])
  assert.deepEqual(cards.map(({ id, role }) => [id, role]), [
    ['moreweb', 'founder'], ['ada', 'contributor'], ['claude', 'ai'], ['you', 'you'],
  ])
  assert.deepEqual(creditCards(null).map((card) => card.role), ['founder', 'you'])
})

test('the credits open from the title bar and from About', () => {
  const read = (path) => readFileSync(new URL(path, import.meta.url), 'utf8')
  assert.match(read('./TitleBar.jsx'), /<SecretMark[\s>]/)
  assert.match(read('./AboutModal.jsx'), /<CreditsModal/)
  const css = read('./credits.css')
  assert.match(css, /prefers-reduced-motion: no-preference/)
  assert.match(css, /data-reduce-motion/)
})

test('the modal sits beside the title bar, so the window buttons stay live', () => {
  const frame = {}
  const body = {}
  assert.equal(modalHost({ querySelector: () => ({ parentElement: frame }), body }), frame)
  assert.equal(modalHost({ querySelector: () => null, body }), body)
  assert.match(readFileSync(new URL('./CreditsModal.jsx', import.meta.url), 'utf8'), /modalHost\(document\)/)
})

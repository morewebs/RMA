import assert from 'node:assert/strict'
import test from 'node:test'
import { cardKey, takesText } from './keys.js'

const press = (key, more = {}) => ({ key, ...more })
const card = (...ids) => ({ kind: 'approval', options: ids.map((id) => ({ id })) })

test("Y allows once on every driver and never picks an always option", () => {
  assert.equal(cardKey(press('y'), card('allow', 'deny')), 'allow')
  assert.equal(cardKey(press('Y'), card('accept', 'acceptForSession', 'decline', 'cancel')), 'accept')
  assert.equal(cardKey(press('y'), card('once', 'always', 'reject')), 'once')
  assert.equal(cardKey(press('y'), card('always', 'reject')), null)
  assert.equal(cardKey(press('y'), card('allow', 'once')), null, 'two ways to allow: the person picks')
  assert.equal(cardKey(press('n'), card('accept', 'decline', 'cancel')), 'decline')
  assert.equal(cardKey(press('n'), card('once', 'reject')), 'reject')
})

test('keys stand down while typing, before the card is armed, and with modifiers', () => {
  const two = card('allow', 'deny')
  assert.equal(cardKey(press('y'), two, { typing: true }), null)
  assert.equal(cardKey(press('y'), two, { armed: false }), null)
  assert.equal(cardKey(press('y', { ctrlKey: true }), two), null)
  assert.equal(cardKey(press('y', { repeat: true }), two), null)
  assert.equal(cardKey(press('Escape'), two), 'later')
})

test('digits pick a question option that exists', () => {
  const question = { kind: 'question', options: [{ id: 'a' }, { id: 'b' }] }
  assert.equal(cardKey(press('2'), question), 'b')
  assert.equal(cardKey(press('3'), question), null)
  assert.equal(cardKey(press('0'), question), null)
  assert.equal(cardKey(press('1'), card('allow')), null)
})

test('a radio or a checkbox does not take characters', () => {
  assert.equal(takesText({ tagName: 'TEXTAREA' }), true)
  assert.equal(takesText({ tagName: 'INPUT', type: 'text' }), true)
  assert.equal(takesText({ tagName: 'INPUT', type: 'radio' }), false)
  assert.equal(takesText({ tagName: 'BUTTON' }), false)
})

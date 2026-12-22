import assert from 'node:assert/strict'
import test from 'node:test'
import { alertEndsAt, borrowForAlert, restoreAfterAlert, showsAlert } from './alerts.js'

test('a request or a diff is never covered', () => {
  for (const card of ['request', 'diff']) assert.equal(showsAlert({ card, followed: 'a' }, 'a', { anyChat: true }), false)
  assert.equal(showsAlert({ card: 'done', followed: 'a' }, 'a'), true)
})

test('another chat takes the card only when any chat may', () => {
  assert.equal(showsAlert({ followed: 'a' }, 'b'), false)
  assert.equal(showsAlert({ followed: 'a' }, 'b', { anyChat: true }), true)
})

test('the followed chat comes back, unless the person moved', () => {
  let state = borrowForAlert({ followed: 'a' }, 'b')
  state = borrowForAlert(state, 'c')
  assert.equal(restoreAfterAlert(state).followed, 'a')
  assert.equal(restoreAfterAlert({ ...state, followed: 'mine' }).followed, 'mine')
  assert.equal(restoreAfterAlert(borrowForAlert({ followed: 'a' }, 'a')).followed, 'a')
})

test('a finish folds after 5.2 s, a failure after 15 s without the pointer', () => {
  assert.equal(alertEndsAt('done', { shownAt: 1000 }), 6200)
  assert.equal(alertEndsAt('done', { shownAt: 1000, pointerOver: true }), null)
  assert.equal(alertEndsAt('done', { shownAt: 1000, pointerLeftAt: 9000 }), 9600)
  assert.equal(alertEndsAt('failed', { shownAt: 1000 }), 16000)
  assert.equal(alertEndsAt('failed', { shownAt: 1000, pointerLeftAt: 5000 }), 20000)
})

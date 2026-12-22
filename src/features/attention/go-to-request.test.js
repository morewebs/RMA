import assert from 'node:assert/strict'
import test from 'node:test'
import { focusRequest, goToRequest } from './go-to-request.js'

test('the oldest waiting chat is the one opened', () => {
  assert.deepEqual(goToRequest([{ chatId: 'a', decisionId: 'd1' }, { chatId: 'b' }]), { chatId: 'a', decisionId: 'd1' })
  assert.equal(goToRequest([]), null)
})

test('the first choice is focused once the card is drawn', () => {
  const seen = []
  const timers = []
  const option = { focus: () => seen.push('focus') }
  const card = { querySelector: () => option, scrollIntoView: () => seen.push('scroll') }
  let drawn = false
  focusRequest('d1', { find: () => (drawn ? card : null), setTimer: (fn) => timers.push(fn) })
  drawn = true
  timers.shift()()
  assert.deepEqual(seen, ['focus', 'scroll'])
  assert.equal(timers.length, 0)
})

test('it gives up after a while', () => {
  let tries = 0
  focusRequest('d1', { find: () => null, setTimer: (fn) => { tries += 1; fn() } })
  assert.equal(tries, 20)
})

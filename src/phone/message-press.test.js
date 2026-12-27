import assert from 'node:assert/strict'
import test from 'node:test'
import { createHold, pressedMessage } from './message-press.js'

const finger = (x = 10, y = 10, more = {}) => ({ isPrimary: true, pointerType: 'touch', clientX: x, clientY: y, target: 'message', ...more })

function setup() {
  const held = []
  let due = null
  const hold = createHold({
    find: (target) => (target === 'message' ? target : null),
    held: (what) => held.push(what),
    wait: (run) => { due = run; return 1 },
    stop: () => { due = null },
  })
  return { hold, held, elapse: () => { due?.(); due = null } }
}

test('a finger held still on a message is felt once', () => {
  const { hold, held, elapse } = setup()
  hold.down(finger())
  hold.move(finger(14, 12))
  elapse()
  elapse()
  assert.deepEqual(held, ['message'])
})

test('a tap, a scroll and a second finger are not a hold', () => {
  const { hold, held, elapse } = setup()
  hold.down(finger())
  hold.cancel()
  elapse()
  hold.down(finger())
  hold.move(finger(10, 24))
  elapse()
  hold.down(finger())
  hold.down(finger(80, 80, { isPrimary: false }))
  elapse()
  assert.deepEqual(held, [])
})

test('a mouse, and a press on nothing, are left alone', () => {
  const { hold, held, elapse } = setup()
  hold.down(finger(10, 10, { pointerType: 'mouse' }))
  elapse()
  hold.down(finger(10, 10, { target: 'button' }))
  elapse()
  assert.deepEqual(held, [])
})

test('a pressed link is offered only when it leads to the web', () => {
  const element = { dataset: { searchMessage: 'm1' } }
  const target = (href) => ({
    closest: (selector) => (selector === '[data-search-message]' ? element
      : selector === 'a[href]' ? { getAttribute: () => href } : null),
  })
  assert.equal(pressedMessage(target('https://example.com')).link, 'https://example.com')
  assert.equal(pressedMessage(target('file:///etc/hosts')).link, null)
  assert.equal(pressedMessage(target(null)).id, 'm1')
})

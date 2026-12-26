import assert from 'node:assert/strict'
import test from 'node:test'
import { BEAT_MS, STALE_MS, createPresence } from './looking.js'

function world() {
  const map = new Map()
  const storage = { getItem: (k) => map.get(k) ?? null, setItem: (k, v) => map.set(k, String(v)), removeItem: (k) => map.delete(k) }
  const win = (owner) => {
    const state = { focused: false }
    return { state, presence: createPresence({ storage, owner, isFocused: () => state.focused }) }
  }
  return { main: win('main'), pop: win('pop') }
}

test('a chat is looked at when a focused window shows it, this one or another', () => {
  const { main, pop } = world()
  main.presence.show(['a'])
  assert.equal(main.presence.sees('a'), false)
  main.state.focused = true
  main.presence.publish()
  assert.equal(main.presence.sees('a'), true)
  main.state.focused = false
  main.presence.release()
  pop.state.focused = true
  pop.presence.show(['b'])
  assert.equal(main.presence.sees('b'), true)
  assert.equal(main.presence.sees('a'), false)
  pop.state.focused = false
  pop.presence.release()
  assert.equal(main.presence.sees('b'), false)
})

test('a window only clears its own record', () => {
  const { main, pop } = world()
  pop.state.focused = true
  pop.presence.show(['b'])
  main.presence.release()
  assert.equal(main.presence.sees('b'), true)
})

test('a focused window trusts what it shows over an old record', () => {
  const { main, pop } = world()
  pop.state.focused = true
  pop.presence.show(['b'])
  main.state.focused = true
  assert.equal(main.presence.sees('b'), false)
})

test('a record left by a window that closed without saying so goes stale', () => {
  const map = new Map()
  const storage = { getItem: (k) => map.get(k) ?? null, setItem: (k, v) => map.set(k, String(v)), removeItem: (k) => map.delete(k) }
  let at = 0
  const pop = createPresence({ storage, owner: 'pop', isFocused: () => true, now: () => at })
  const main = createPresence({ storage, owner: 'main', isFocused: () => false, now: () => at })
  pop.show(['b'])
  at = STALE_MS - 1
  assert.equal(main.sees('b'), true)
  at = STALE_MS
  assert.equal(main.sees('b'), false)
  pop.publish()
  assert.equal(main.sees('b'), true, 'a heartbeat keeps it')
  assert.ok(BEAT_MS * 2 < STALE_MS)
})

test('a chat counts as on screen in any window that is not hidden, focused or not', () => {
  const map = new Map()
  const storage = { getItem: (k) => map.get(k) ?? null, setItem: (k, v) => map.set(k, String(v)), removeItem: (k) => map.delete(k) }
  let at = 0
  let hidden = false
  const pop = createPresence({ storage, owner: 'pop', isFocused: () => false, isHidden: () => hidden, now: () => at })
  const main = createPresence({ storage, owner: 'main', isFocused: () => true, now: () => at })
  main.show(['a'])
  pop.show(['b'])
  assert.deepEqual(['a', 'b', 'c'].map(main.onScreen), [true, true, false])
  assert.equal(main.sees('b'), false, 'on screen is not looked at')
  hidden = true
  pop.publish()
  assert.equal(main.onScreen('b'), false)
  hidden = false
  pop.publish()
  at = STALE_MS
  assert.equal(main.onScreen('b'), false, 'a window that is gone does not count')
  pop.publish()
  pop.leave()
  assert.equal(main.onScreen('b'), false)
})

test('a window hears when it shows another chat', () => {
  const heard = []
  const main = createPresence({ storage: null, owner: 'main', isFocused: () => true })
  const off = main.onShown((onScreen) => heard.push(onScreen('a')))
  main.show(['a'])
  main.show([])
  off()
  main.show(['a'])
  assert.deepEqual(heard, [true, false])
})

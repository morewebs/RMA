import assert from 'node:assert/strict'
import test from 'node:test'
import { MAX_QUEUED, MAX_VISIBLE, createToastStore } from './toasts.js'

function clock() {
  let time = 0
  let next = 1
  const timers = new Map()
  return {
    now: () => time,
    setTimer: (fn, ms) => { timers.set(next, { fn, at: time + ms }); return next++ },
    clearTimer: (id) => timers.delete(id),
    run(ms) {
      const end = time + ms
      for (;;) {
        const due = [...timers].filter(([, t]) => t.at <= end).sort((a, b) => a[1].at - b[1].at)[0]
        if (!due) break
        timers.delete(due[0])
        time = due[1].at
        due[1].fn()
      }
      time = end
    },
  }
}

const make = () => {
  const time = clock()
  const store = createToastStore(time)
  const titles = () => store.read().filter((t) => !t.leaving).map((t) => t.title)
  return { time, store, titles }
}

test('whoever sent a toast hears once when it left', () => {
  const { time, store } = make()
  let gone = 0
  const onGone = () => { gone += 1 }
  store.push({ title: 'a', duration: 1000, onGone })
  store.hold('pointer')
  time.run(5000)
  assert.equal(gone, 0)
  store.release('pointer')
  time.run(5000)
  assert.equal(gone, 1)
  for (let i = 0; i < MAX_VISIBLE; i += 1) store.push({ title: String(i), sticky: true })
  store.push({ title: 'waits', key: 'w', onGone })
  store.dismissKey('w')
  assert.equal(gone, 2)
})

test('a toast leaves after its time, through a leaving state', () => {
  const { time, store, titles } = make()
  store.push({ title: 'a', duration: 1000 })
  time.run(999)
  assert.deepEqual(titles(), ['a'])
  time.run(1)
  assert.equal(store.read()[0].leaving, true)
  time.run(1000)
  assert.equal(store.read().length, 0)
})

test('a sticky toast stays until dismissed by key', () => {
  const { time, store, titles } = make()
  store.push({ title: 'ask', key: 'approval:1', sticky: true })
  time.run(10 * 60_000)
  assert.deepEqual(titles(), ['ask'])
  store.dismissKey('approval:1')
  time.run(1000)
  assert.equal(store.read().length, 0)
})

test('the same key replaces in place', () => {
  const { store, titles } = make()
  store.push({ title: 'a', key: 'k' })
  store.push({ title: 'b' })
  store.push({ title: 'c', key: 'k' })
  assert.deepEqual(titles(), ['c', 'b'])
})

test('overflow waits its turn and its time starts when shown', () => {
  const { time, store, titles } = make()
  for (let i = 0; i < MAX_VISIBLE + 1; i += 1) store.push({ title: `t${i}`, duration: 1000 })
  assert.equal(titles().length, MAX_VISIBLE)
  time.run(1500)
  assert.deepEqual(titles(), [`t${MAX_VISIBLE}`])
  time.run(1000)
  assert.equal(titles().length, 0)
})

test('a request pushes a passing card out of a full stack, never another request', () => {
  const { time, store, titles } = make()
  store.push({ title: 'ask', sticky: true, urgent: true })
  for (let i = 1; i < MAX_VISIBLE; i += 1) store.push({ title: `n${i}` })
  store.push({ title: 'ask2', sticky: true, urgent: true })
  time.run(0)
  assert.ok(titles().includes('ask') && titles().includes('ask2'))
  assert.ok(!titles().includes('n1'))
})

test('the waiting queue is bounded and keeps requests', () => {
  const { store } = make()
  for (let i = 0; i < MAX_VISIBLE; i += 1) store.push({ title: `v${i}`, sticky: true, urgent: true })
  store.push({ title: 'first', sticky: true, urgent: true })
  for (let i = 0; i < MAX_QUEUED + 5; i += 1) store.push({ title: `q${i}` })
  assert.equal(store.waiting(), MAX_QUEUED)
  store.dismiss(store.read()[0].id)
  assert.ok(store.read().some((t) => t.title === 'first' && !t.leaving))
})

test('a group keeps only its newest', () => {
  const { store, titles } = make()
  for (const title of ['a', 'b', 'c', 'd']) store.push({ title, group: 'plugin', groupLimit: 3 })
  assert.deepEqual(titles(), ['b', 'c', 'd'])
})

test('holding pauses the countdown', () => {
  const { time, store, titles } = make()
  store.push({ title: 'a', duration: 1000 })
  time.run(600)
  store.hold('pointer')
  time.run(5000)
  assert.deepEqual(titles(), ['a'])
  store.release('pointer')
  time.run(399)
  assert.deepEqual(titles(), ['a'])
  time.run(2)
  assert.deepEqual(titles(), [])
})

test('subscribers hear changes and the list keeps its identity between them', () => {
  const { store } = make()
  let calls = 0
  store.subscribe(() => { calls += 1 })
  const before = store.read()
  assert.equal(store.read(), before)
  store.push({ title: 'a' })
  assert.equal(calls, 1)
  assert.notEqual(store.read(), before)
})

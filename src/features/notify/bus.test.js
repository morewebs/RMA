import assert from 'node:assert/strict'
import test from 'node:test'
import { createToastStore } from '../../toasts.js'
import { BURST_MS, createNotifyBus } from './bus.js'
import { createNotifyStore } from './prefs.js'

function setup({ hour = 12, focused = false } = {}) {
  const map = new Map()
  const storage = { getItem: (k) => map.get(k) ?? null, setItem: (k, v) => map.set(k, String(v)) }
  const store = createNotifyStore({ storage })
  const toasts = createToastStore({ setTimer: () => 0, clearTimer: () => {} })
  const played = []
  const state = { focused }
  const bus = createNotifyBus({
    store,
    toasts,
    storage,
    play: async (cue) => { played.push(cue); return true },
    isFocused: () => state.focused,
    now: () => new Date(2026, 0, 5, hour),
  })
  const cards = () => toasts.read().filter((t) => !t.leaving)
  return { bus, store, toasts, played, state, cards, storage }
}

test('an approval makes one sticky card and one cue, however often it is told', () => {
  const { bus, played, cards } = setup()
  bus.notify('approval', { key: 'approval:1', chatId: 'c', title: 'Fix it' })
  const again = bus.notify('approval', { key: 'approval:1', chatId: 'c', title: 'Fix it' })
  assert.equal(again.reason, 'duplicate')
  assert.deepEqual(played, ['approval'])
  assert.equal(cards().length, 1)
  assert.equal(cards()[0].sticky, true)
  assert.equal(cards()[0].chatId, 'c')
})

test('settling a request takes its card away and tells channels', () => {
  const { bus, cards } = setup()
  const retracted = []
  bus.registerChannel('island', { deliver: () => {}, retract: (key) => retracted.push(key) })
  bus.notify('question', { key: 'question:1' })
  bus.settle('question:1')
  assert.equal(cards().length, 0)
  assert.deepEqual(retracted, ['question:1'])
})

test('a finish in the chat being looked at is silent; a request still sounds, without a card', () => {
  const { bus, played, cards } = setup()
  bus.registerLooking((kind, payload) => payload.chatId === 'seen')
  assert.equal(bus.notify('finished', { chatId: 'seen' }).reason, 'looking')
  assert.equal(bus.notify('failed', { chatId: 'seen' }).reason, 'looking')
  bus.notify('approval', { chatId: 'seen' })
  assert.deepEqual(played, ['approval'])
  assert.equal(cards().length, 0)
  bus.notify('finished', { chatId: 'seen', quietWhenLooking: false })
  assert.equal(cards().length, 1)
  assert.equal(bus.isLooking('finished', { chatId: 'other' }), false)
})

test('quiet hours silence finishes but not requests, and cards still arrive', () => {
  const { bus, store, played, cards } = setup({ hour: 23 })
  store.setQuiet({ on: true })
  const island = []
  bus.registerChannel('island', { deliver: (n) => island.push(n.kind) })
  const os = []
  bus.registerChannel('os', { deliver: (n) => os.push([n.kind, n.silent]) })
  bus.notify('finished', {})
  bus.notify('question', {})
  assert.deepEqual(played, ['question'])
  assert.deepEqual(island, ['question'])
  assert.deepEqual(os, [['finished', true], ['question', false]])
  assert.equal(cards().length, 2)
  assert.equal(bus.isQuietHours(), true)
})

test('the switches turn each part off', () => {
  const { bus, store, played, cards } = setup()
  bus.notify('finished', {})
  assert.deepEqual(played, ['finished'])
  assert.equal(cards().length, 1)
  store.setCards(false)
  assert.equal(cards().length, 0)
  bus.notify('failed', {})
  assert.deepEqual(played, ['finished', 'failed'])
  assert.equal(cards().length, 0)
  store.setCards(true)
  store.setKind('limited', 'toast', false)
  bus.notify('limited', {})
  assert.equal(cards().length, 0)
})

test('channels: os only unfocused, push off by default, practice never pushed, skips honoured', () => {
  const { bus, store, state } = setup()
  const got = []
  for (const name of ['os', 'island', 'push']) bus.registerChannel(name, { deliver: () => got.push(name) })
  bus.notify('bot_done', {})
  assert.deepEqual(got.splice(0), ['os', 'island'])
  store.setSystem(false)
  bus.notify('bot_done', {})
  assert.deepEqual(got.splice(0), ['island'])
  store.setSystem(true)
  state.focused = true
  store.setKind('approval', 'push', true)
  bus.notify('approval', {})
  assert.deepEqual(got.splice(0), ['island', 'push'])
  bus.notify('approval', { practice: true })
  assert.deepEqual(got.splice(0), ['island'])
  bus.notify('bot_done', { quiet: ['island', 'sound'] })
  assert.deepEqual(got.splice(0), [])
})

test('a failing adapter does not stop the rest, and unregistering works', () => {
  const { bus } = setup()
  let island = 0
  bus.registerChannel('os', { deliver: () => { throw new Error('no') } })
  const off = bus.registerChannel('island', { deliver: () => { island += 1 } })
  bus.notify('finished', {})
  off()
  bus.notify('finished', {})
  assert.equal(island, 1)
})

test('a hold (pause) silences sound and island, not the card', () => {
  const { bus, played, cards } = setup()
  const got = []
  bus.registerChannel('island', { deliver: () => got.push(1) })
  const off = bus.registerHold(() => true)
  bus.notify('approval', {})
  assert.deepEqual([played, got], [[], []])
  assert.equal(cards().length, 1)
  off()
  bus.notify('approval', {})
  assert.deepEqual(played, ['approval'])
})

test('listeners hear every accepted notification with its flags', () => {
  const { bus } = setup()
  const heard = []
  bus.registerLooking(() => true)
  bus.onNotify((n) => heard.push([n.kind, n.looking]))
  bus.notify('finished', {})
  assert.deepEqual(heard, [['finished', true]])
  assert.equal(bus.notify('nonsense').reason, 'unknown')
})

test('two windows on one computer make one noise for one event', () => {
  const first = setup()
  const played = []
  const second = createNotifyBus({
    store: first.store,
    toasts: createToastStore({ setTimer: () => 0, clearTimer: () => {} }),
    storage: first.storage,
    play: async (cue) => { played.push(cue); return true },
  })
  first.bus.notify('finished', { key: 'finished:c:1' })
  second.notify('finished', { key: 'finished:c:1' })
  assert.deepEqual([first.played, played], [['finished'], []])
})

test('words: a payload title wins and each kind has its own', () => {
  const { bus, cards } = setup()
  bus.notify('focus', { phase: 'rest' })
  bus.notify('service', { title: 'CI failed', body: 'on main', tone: 'failure', sticky: true })
  assert.equal(cards()[0].title, 'Focus timer')
  assert.equal(cards()[0].body, 'Rest')
  assert.equal(cards()[0].duration, 8000)
  assert.equal(cards()[1].title, 'CI failed')
  assert.equal(cards()[1].sticky, true)
  assert.equal(cards()[1].tone, 'red')
})

test('a burst of one cue rings once, and a later one rings again', () => {
  let at = 0
  const played = []
  const bus = createNotifyBus({
    store: setup().store,
    toasts: createToastStore({ setTimer: () => 0, clearTimer: () => {} }),
    play: async (cue) => { played.push(cue); return true },
    now: () => new Date(2026, 0, 5, 12, 0, 0, at),
  })
  for (let chat = 0; chat < 6; chat++) bus.notify('finished', { key: `finished:${chat}` })
  bus.notify('approval', { key: 'request:1' })
  assert.deepEqual(played, ['finished', 'approval'])
  at = BURST_MS
  bus.notify('finished', { key: 'finished:later' })
  assert.deepEqual(played, ['finished', 'approval', 'finished'])
})

test('a window whose audio is still locked leaves the noise to one that can play', () => {
  const first = setup()
  const heard = []
  const build = (canPlay, name) => createNotifyBus({
    store: first.store,
    toasts: createToastStore({ setTimer: () => 0, clearTimer: () => {} }),
    storage: first.storage,
    canPlay: () => canPlay,
    play: async () => { if (canPlay) heard.push(name); return canPlay },
  })
  build(false, 'locked').notify('finished', { key: 'finished:c:9' })
  build(true, 'open').notify('finished', { key: 'finished:c:9' })
  assert.deepEqual(heard, ['open'])
})

test('a producer that already found the person looking says so', () => {
  const { bus, played, cards } = setup()
  assert.equal(bus.notify('finished', { looking: true }).reason, 'looking')
  bus.notify('approval', { looking: true })
  assert.deepEqual(played, ['approval'])
  assert.equal(cards().length, 0)
})

test('switching cards off leaves a note a feature put in the stack itself', () => {
  const { bus, store, toasts, cards } = setup()
  toasts.push({ title: 'The screen could not be captured', tone: 'red' })
  bus.notify('finished', {})
  store.setCards(false)
  assert.deepEqual(cards().map((toast) => toast.title), ['The screen could not be captured'])
})

test('no card for a chat on screen in any window, and its card leaves once it is shown', () => {
  const shown = new Set(['pane'])
  const toasts = createToastStore({ setTimer: () => 0, clearTimer: () => {} })
  const bus = createNotifyBus({ store: setup().store, toasts, play: async () => true, isOnScreen: (id) => shown.has(id) })
  const cards = () => toasts.read().filter((toast) => !toast.leaving).map((toast) => toast.chatId)
  bus.notify('approval', { key: 'a', chatId: 'pane' })
  assert.deepEqual(cards(), [])
  bus.notify('approval', { key: 'b', chatId: 'other' })
  bus.notify('finished', { key: 'c', chatId: 'loud', quietWhenLooking: false })
  assert.deepEqual(cards(), ['other', 'loud'])
  bus.clearShown((id) => id === 'other' || id === 'loud')
  assert.deepEqual(cards(), ['loud'])
})

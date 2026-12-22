import assert from 'node:assert/strict'
import { test } from 'node:test'
import {
  MAX_SLOTS, chooseMainApp, createSlotTracker, cycleSlot, islandSlots, openingView, otherSlots, pressSlot,
  requestFocus, restoreFocus, sanitizeSlots, slotByNumber, toggleSlot, turnDetail,
} from './slots.js'

const chat = (id, patch = {}) => ({ id, harness: 'codex', botId: null, status: 'idle', attention: null, updatedAt: 1, turnAt: 1, badge: null, ...patch })

test('an unknown main App is the default, and the main and duplicates leave the list', () => {
  assert.deepEqual(sanitizeSlots({ mainApp: 'nonsense', slots: ['app:claude', 'app:codex', 'app:codex', 'x', 'bot:a'] }),
    { mainApp: 'app:claude', slots: ['app:codex', 'bot:a'] })
  assert.equal(sanitizeSlots({ slots: ['bot:1', 'bot:2', 'bot:3', 'bot:4', 'bot:5'] }).slots.length, MAX_SLOTS)
})

test('the main App, an unknown id and a fifth slot change nothing', () => {
  const four = { mainApp: 'app:claude', slots: ['bot:1', 'bot:2', 'bot:3', 'bot:4'] }
  assert.equal(toggleSlot(four, 'app:claude'), null)
  assert.equal(toggleSlot(four, 'weather'), null)
  assert.equal(toggleSlot(four, 'app:codex'), null)
  assert.deepEqual(toggleSlot(four, 'bot:2'), ['bot:1', 'bot:3', 'bot:4'])
})

test('choosing a main App takes it out of the slots, and a Bot cannot be main', () => {
  const now = { mainApp: 'app:claude', slots: ['app:codex', 'bot:1'] }
  assert.deepEqual(chooseMainApp(now, 'app:codex'), { mainApp: 'app:codex', slots: ['bot:1'] })
  assert.equal(chooseMainApp(now, 'bot:1'), null)
})

test('main first, then Apps outside the catalog, then catalog order', () => {
  const slots = islandSlots({ mainApp: 'app:claude', slots: ['bot:1', 'app:codex'] },
    [chat('a', { harness: 'grok', status: 'working' }), chat('b', { harness: 'pi' })])
  assert.deepEqual(slots.map((s) => s.id), ['app:claude', 'app:codex', 'app:grok', 'bot:1'])
  const outside = islandSlots({ mainApp: 'app:claude', slots: ['app:codex'] }, [chat('p', { harness: 'my-plugin', status: 'working' })])
  assert.deepEqual(outside.map((s) => s.id), ['app:claude', 'app:my-plugin', 'app:codex'])
})

test('a chat that fails wears the failed badge, and a first look is not news', () => {
  const tracker = createSlotTracker()
  assert.equal(tracker.observe([chat('a', { status: 'failed' })])[0].badge, null)
  tracker.observe([chat('b', { status: 'working' })])
  assert.equal(tracker.observe([chat('b', { status: 'failed' })])[0].badge, 'failed')
  assert.equal(tracker.observe([chat('b', { status: 'working' })])[0].badge, null)
})

test('the slot follows the latest turn, and a waiting chat holds it', () => {
  const tracker = createSlotTracker()
  const one = (rows) => islandSlots({ mainApp: 'app:codex', slots: [] }, tracker.observe(rows))[0]
  one([chat('old', { status: 'working', updatedAt: 1 }), chat('new', { updatedAt: 2 })])
  assert.equal(one([chat('old', { status: 'working', updatedAt: 9 }), chat('new', { status: 'working', updatedAt: 3 })]).chat.id, 'new')
  const waiting = one([chat('old', { status: 'waiting', attention: { since: 1 }, updatedAt: 9 }), chat('new', { status: 'working', updatedAt: 3 })])
  assert.deepEqual([waiting.chat.id, waiting.state], ['old', 'waiting'])
})

const slots = ['a', 'b', 'c', 'd', 'e', 'f'].map((id) => ({ id, chat: null, state: 'idle' }))

test('the other faces are at most four and never the focused one', () => {
  assert.deepEqual(otherSlots(slots, 'b').map((s) => s.id), ['a', 'c', 'd', 'e'])
})

test('cycling wraps both ways and a number past the end does nothing', () => {
  assert.equal(cycleSlot(slots, 'f', 1), 'a')
  assert.equal(cycleSlot(slots, 'a', -1), 'f')
  assert.equal(slotByNumber(slots, 3), 'c')
  assert.equal(slotByNumber(slots, 9), null)
})

test('a request comes first, then nothing running, then the overview', () => {
  assert.equal(openingView({ request: {}, slots }), 'request')
  assert.equal(openingView({ request: null, slots }), 'empty')
  assert.equal(openingView({ request: null, slots: [{ id: 'a', state: 'finished', chat: {} }] }), 'overview')
  // A turn that is over still has its last words to show.
  assert.equal(openingView({ request: null, slots: [{ id: 'a', state: 'idle', chat: {} }] }), 'overview')
})

test('pressing a face: the waiting one shows its card, the setting opens, Shift pops out', () => {
  const slot = { id: 'a', chat: { id: 'c' }, state: 'working' }
  assert.deepEqual(pressSlot(slot, {}), { view: 'overview', open: null })
  assert.deepEqual(pressSlot(slot, { clickOpens: true }), { view: 'overview', open: { popout: false } })
  assert.deepEqual(pressSlot(slot, { shift: true }), { view: 'overview', open: { popout: true } })
  assert.deepEqual(pressSlot(slot, { clickOpens: true, requestChatId: 'c' }), { view: 'request', open: null })
})

test('the face in front before a request comes back, unless it has gone', () => {
  const begun = requestFocus({ focus: 'a', remembered: null }, 'b')
  assert.deepEqual(begun, { focus: 'b', remembered: 'a' })
  // The next request takes the card without forgetting where you were.
  const next = requestFocus(begun, 'c')
  assert.deepEqual(next, { focus: 'c', remembered: 'a' })
  assert.deepEqual(restoreFocus(next, slots), { focus: 'a', remembered: null })
  assert.deepEqual(restoreFocus(next, slots.slice(1)), { focus: 'c', remembered: null })
})

test('the step count is the turn’s, capped at 20, and the last words show once it is over', () => {
  const tool = (i, result) => ({ kind: 'tool', name: `Tool${i}`, input: {}, result })
  const timeline = [tool(0, 'x'), { kind: 'message', role: 'user' }, ...Array.from({ length: 25 }, (_, i) => tool(i, 'x'))]
  assert.deepEqual(turnDetail({ timeline }, 'working'), { line: 'Tool24', step: 20, steps: 20, final: null })
  const said = [...timeline, { kind: 'message', role: 'agent', text: 'All done.\nMore.' }]
  assert.equal(turnDetail({ timeline: said }, 'idle').final, 'All done. More.')
  assert.deepEqual(turnDetail({ timeline: [] }, 'idle'), { line: null, step: 0, steps: 0, final: null })
})

const prefsOf = (mainApp, slots = []) => ({ mainApp, slots })

test('a finished mark lasts 5.2 s, and an undeclared slot leaves with it', () => {
  let at = 0
  const tracker = createSlotTracker({ now: () => at })
  const read = (status) => tracker.observe([chat('a', { harness: 'grok', status, updatedAt: 5 })])
  const ids = (rows) => islandSlots(prefsOf('app:claude'), rows).map((s) => s.id)
  read('working')
  assert.equal(tracker.expiresIn(), null)
  assert.equal(read('idle')[0].badge, 'finished')
  assert.equal(tracker.expiresIn(), 5200)
  at = 5199
  assert.deepEqual(ids(read('idle')), ['app:claude', 'app:grok'])
  at = 5200
  assert.equal(read('idle')[0].badge, null)
  assert.deepEqual(ids(read('idle')), ['app:claude'])
  assert.equal(tracker.expiresIn(), null)
})

test('looking at a finished face does not take it away under the pointer', () => {
  let at = 0
  const tracker = createSlotTracker({ now: () => at })
  const read = (status) => tracker.observe([chat('a', { harness: 'grok', status })])
  read('working')
  read('idle')
  tracker.seen('a')
  const [, grok] = islandSlots(prefsOf('app:claude'), read('idle'))
  assert.deepEqual([grok.id, grok.chat.id, grok.state], ['app:grok', 'a', 'idle'])
})

test('a declared slot keeps the chat of its last turn, for its final words', () => {
  let at = 0
  const tracker = createSlotTracker({ now: () => at })
  const read = (status) => tracker.observe([chat('old', { updatedAt: 1 }), chat('a', { status, updatedAt: 5 })])
  read('working')
  read('idle')
  at = 60_000
  const [slot] = islandSlots(prefsOf('app:codex'), read('idle'))
  assert.deepEqual([slot.chat.id, slot.state], ['a', 'idle'])
  // A chat never seen running is not picked up.
  assert.equal(islandSlots(prefsOf('app:codex'), [chat('old', { ran: false })])[0].chat, null)
})

test('a failed face being read stays until another is in front', () => {
  const tracker = createSlotTracker()
  const read = (status) => tracker.observe([chat('a', { harness: 'grok', status })])
  read('working')
  read('failed')
  tracker.seen('a')
  const rows = read('failed')
  assert.deepEqual(islandSlots(prefsOf('app:claude'), rows).map((s) => s.id), ['app:claude'])
  assert.deepEqual(islandSlots(prefsOf('app:claude'), rows, { front: 'app:grok' }).map((s) => s.id), ['app:claude', 'app:grok'])
})

test('a slot for something that is gone is dropped, not drawn as an id', () => {
  const known = (id) => id !== 'bot:gone'
  assert.deepEqual(sanitizeSlots(prefsOf('app:claude', ['bot:gone', 'bot:a']), known).slots, ['bot:a'])
  assert.deepEqual(islandSlots(prefsOf('app:claude', ['bot:gone']), [], { known }).map((s) => s.id), ['app:claude'])
})

import assert from 'node:assert/strict'
import { test } from 'node:test'
import { ISLAND_ACTIONS, rebind } from '../../shortcuts.js'
import { isEngineKey, islandKeyAction } from './keys.js'

const press = (code, extra = {}) => ({ code, key: code.replace(/^(Key|Digit)/, ''), ctrlKey: true, altKey: false, shiftKey: false, metaKey: false, ...extra })
const open = { open: true, overrides: {} }

test('Ctrl with arrows, digits, comma and P act in the open island', () => {
  assert.deepEqual(islandKeyAction(press('ArrowRight'), open), { kind: 'cycle', delta: 1 })
  assert.deepEqual(islandKeyAction(press('ArrowLeft'), open), { kind: 'cycle', delta: -1 })
  assert.deepEqual(islandKeyAction(press('Digit3'), open), { kind: 'slot', number: 3 })
  assert.deepEqual(islandKeyAction(press('Comma'), open), { kind: 'settings' })
  assert.deepEqual(islandKeyAction(press('KeyP'), open), { kind: 'pin' })
})

test('nothing while closed, or with Alt, Shift or the Windows key', () => {
  assert.equal(islandKeyAction(press('KeyP'), { open: false }), null)
  for (const extra of [{ altKey: true }, { shiftKey: true }, { metaKey: true }, { ctrlKey: false }]) {
    assert.equal(islandKeyAction(press('KeyP', extra), open), null)
  }
})

test('arrows are left to text fields, and pin is refused while a request waits', () => {
  assert.equal(islandKeyAction(press('ArrowRight'), { ...open, inTextField: true }), null)
  assert.equal(islandKeyAction(press('KeyP'), { ...open, requestWaiting: true }), null)
})

test('Esc folds for later with a request, collapses unless pinned', () => {
  const esc = { key: 'Escape' }
  assert.deepEqual(islandKeyAction(esc, { open: true, requestWaiting: true, pinned: true }), { kind: 'foldForLater' })
  assert.equal(islandKeyAction(esc, { open: true, pinned: true }), null)
  assert.deepEqual(islandKeyAction(esc, { open: true }), { kind: 'collapse' })
})

test('the island keys are their own scope and can be rebound', () => {
  assert.equal(new Set(ISLAND_ACTIONS.map((a) => a.id)).size, ISLAND_ACTIONS.length)
  assert.equal(new Set(ISLAND_ACTIONS.map((a) => a.keys)).size, ISLAND_ACTIONS.length)
  const { overrides, displaced } = rebind({}, 'island-pin', 'Mod+J')
  // Mod+J is the browser's in the console: another scope keeps it.
  assert.deepEqual(displaced, [])
  assert.deepEqual(islandKeyAction(press('KeyJ'), { open: true, overrides }), { kind: 'pin' })
  assert.equal(islandKeyAction(press('KeyP'), { open: true, overrides }), null)
})

test('the engine’s own print, find and reload keys are stopped', () => {
  for (const code of ['KeyP', 'KeyF', 'KeyR', 'KeyS', 'KeyG', 'KeyJ', 'KeyO', 'KeyU']) assert.equal(isEngineKey(press(code)), true, code)
  assert.equal(isEngineKey({ key: 'F5' }), true)
  assert.equal(isEngineKey({ key: 'F3' }), true)
  for (const code of ['KeyA', 'KeyC', 'KeyV', 'KeyX', 'KeyZ']) assert.equal(isEngineKey(press(code)), false, code)
  assert.equal(isEngineKey(press('KeyP', { ctrlKey: false })), false)
})

test('Ctrl+K clears the new chat card and does nothing elsewhere', () => {
  const event = { key: 'k', code: 'KeyK', ctrlKey: true }
  assert.deepEqual(islandKeyAction(event, { open: true, view: 'new' }), { kind: 'newChat' })
  assert.equal(islandKeyAction(event, { open: true, view: 'overview' }), null)
})

test('Ctrl+K does not clear a new chat that is on its way', () => {
  const card = { ...open, view: 'new' }
  assert.deepEqual(islandKeyAction(press('KeyK'), card), { kind: 'newChat' })
  assert.equal(islandKeyAction(press('KeyK'), { ...card, sending: true }), null)
})

test('Ctrl+E shows the changes from the overview, and puts them away again', () => {
  assert.deepEqual(islandKeyAction(press('KeyE'), { ...open, view: 'overview' }), { kind: 'changes' })
  assert.deepEqual(islandKeyAction(press('KeyE'), { ...open, view: 'changes' }), { kind: 'changes' })
  for (const view of ['new', 'request', 'drop', 'quick']) assert.equal(islandKeyAction(press('KeyE'), { ...open, view }), null, view)
})

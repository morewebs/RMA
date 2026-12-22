import assert from 'node:assert/strict'
import test from 'node:test'
import { GLOBAL_KEY_DEFAULTS, endsPause } from './global-key-table.js'
import { displayKeys, recordNotice, recordPress, shortcutTag } from './global-keys-record.js'

const press = (code, key = '', mods = '') => recordPress({
  code, key,
  ctrlKey: mods.includes('c'), altKey: mods.includes('a'), shiftKey: mods.includes('s'), metaKey: mods.includes('w'),
})

test('a modifier alone waits, bare Escape cancels, bare Backspace and Delete clear', () => {
  assert.equal(press('ControlLeft', 'Control', 'c').kind, 'pending')
  assert.equal(press('Escape').kind, 'cancel')
  assert.equal(press('Backspace').kind, 'clear')
  assert.equal(press('Delete').kind, 'clear')
})

test('a key needs Ctrl, Alt or Win, and Shift is not enough', () => {
  assert.equal(press('KeyN', 'n').kind, 'needs-modifier')
  assert.equal(press('KeyN', 'N', 's').kind, 'needs-modifier')
  assert.equal(press('MediaPlayPause', '', 'c').kind, 'unsupported')
})

test('AltGr characters are refused, and Win makes it a shortcut again', () => {
  assert.deepEqual(press('KeyE', '€', 'ca'), { kind: 'types-character', char: '€' })
  assert.deepEqual(press('Digit2', 'é', 'ca'), { kind: 'types-character', char: 'é' })
  assert.deepEqual(press('BracketLeft', 'Dead', 'ca'), { kind: 'types-character', char: '´' })
  assert.deepEqual(press('Digit2', 'é', 'caw'), { kind: 'keys', keys: 'Ctrl+Alt+Win+2' })
})

test('keys are written Ctrl, Alt, Shift, Win, then the key', () => {
  assert.deepEqual(press('ArrowRight', 'ArrowRight', 'wsac'), { kind: 'keys', keys: 'Ctrl+Alt+Shift+Win+Right' })
  assert.equal(displayKeys('Ctrl+Alt+Right'), 'Ctrl+Alt+→')
  assert.equal(displayKeys(null), '')
})

test('each refusal has its words', () => {
  assert.equal(shortcutTag('os-refused'), 'Taken by another app')
  assert.equal(shortcutTag('in-app', { action: 'New chat' }), 'Used in RMA: New chat')
  assert.equal(shortcutTag('active'), null)
  assert.equal(recordNotice('needs-modifier'), 'Add Ctrl, Alt or Win to the key.')
  assert.equal(recordNotice('pending'), null)
})

test('the defaults are complete, distinct, and only the island toggle starts off', () => {
  assert.equal(GLOBAL_KEY_DEFAULTS.length, 10)
  assert.equal(new Set(GLOBAL_KEY_DEFAULTS.map((each) => each.keys)).size, 10)
  assert.deepEqual(GLOBAL_KEY_DEFAULTS.filter((each) => !each.on).map((each) => each.id), ['island-toggle'])
})

test('which shortcuts end a pause', () => {
  assert.equal(endsPause('island-chat'), true)
  assert.equal(endsPause('island-toggle'), false)
  assert.equal(endsPause('island-toggle', { opening: true }), true)
  assert.equal(endsPause('go-to-request', { waiting: true }), true)
  assert.equal(endsPause('mute-sounds', { waiting: true }), false)
})

import assert from 'node:assert/strict'
import { test } from 'node:test'
import { nativeKeys, shownKeys, statusWords } from './hotkey.js'

test('a pressed combination is stored the way the shell reads it, and needs Ctrl or Alt', () => {
  assert.equal(nativeKeys('Mod+Alt+N', false), 'Control+Alt+N')
  assert.equal(nativeKeys('Mod+N', true), 'Super+N')
  assert.equal(nativeKeys('Shift+N', false), null)
  assert.equal(nativeKeys(null, false), null)
  assert.equal(shownKeys('Control+Alt+N'), 'Ctrl+Alt+N')
})

test('a key that cannot work says why, and a working one says nothing', () => {
  assert.equal(statusWords({ keys: 'Control+N', status: 'active' }), '')
  assert.equal(statusWords(null), '')
  assert.match(statusWords({ keys: 'Control+N', status: 'in-app' }), /already used inside RMA/)
  assert.match(statusWords({ keys: 'Control+N', status: 'os-refused' }), /another app/)
})

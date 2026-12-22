import assert from 'node:assert/strict'
import { test } from 'node:test'
import { islandKeyAction } from './keys.js'

const key = (name, mods = {}) => ({ key: name, ctrlKey: false, altKey: false, shiftKey: false, metaKey: false, ...mods })
const open = { open: true, requestWaiting: false, pinned: false }

test('Esc folds, folds a request for later, and does nothing while pinned', () => {
  assert.equal(islandKeyAction(key('Escape'), open), 'collapse')
  assert.equal(islandKeyAction(key('Escape'), { ...open, requestWaiting: true, pinned: true }), 'foldForLater')
  assert.equal(islandKeyAction(key('Escape'), { ...open, pinned: true }), null)
  assert.equal(islandKeyAction(key('Escape'), { ...open, open: false }), null)
})

test('Ctrl+P pins, never while a request waits', () => {
  assert.equal(islandKeyAction(key('p', { ctrlKey: true }), open), 'pin')
  assert.equal(islandKeyAction(key('P', { ctrlKey: true }), open), 'pin')
  assert.equal(islandKeyAction(key('p', { ctrlKey: true }), { ...open, requestWaiting: true }), null)
})

test('the key is Ctrl alone, or Cmd on a Mac', () => {
  for (const mods of [{}, { ctrlKey: true, altKey: true }, { ctrlKey: true, shiftKey: true }, { ctrlKey: true, metaKey: true }]) {
    assert.equal(islandKeyAction(key('p', mods), open), null)
  }
  assert.equal(islandKeyAction(key('p', { metaKey: true }), { ...open, mac: true }), 'pin')
  assert.equal(islandKeyAction(key('p', { ctrlKey: true }), { ...open, mac: true }), null)
})

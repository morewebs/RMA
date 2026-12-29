import assert from 'node:assert/strict'
import test from 'node:test'
import { keyWord, typedBetween, withCtrl } from './keys.js'

test('Ctrl makes the signs a shell knows', () => {
  assert.equal(withCtrl('c'), '\x03')
  assert.equal(withCtrl('D'), '\x04')
  assert.equal(withCtrl('['), '\x1b')
  assert.equal(withCtrl(' '), '\x00')
  assert.equal(withCtrl('é'), null)
})

test('arrows follow what the program asked for', () => {
  assert.equal(keyWord('ArrowUp'), '\x1b[A')
  assert.equal(keyWord('ArrowUp', { app: true }), '\x1bOA')
  assert.equal(keyWord('ArrowLeft', { ctrl: true, app: true }), '\x1b[1;5D')
  assert.equal(keyWord('Tab', { shift: true }), '\x1b[Z')
  assert.equal(keyWord('r', { ctrl: true }), '\x12')
  assert.equal(keyWord('r'), null)
})

test("a phone keyboard's changes become the keys that were meant", () => {
  assert.equal(typedBetween('  ', '  l'), 'l')
  assert.equal(typedBetween('  ls', '  l'), '\x7f')
  assert.equal(typedBetween('  gti', '  git'), '\x7f\x7fit')
  assert.equal(typedBetween('  ls', '  ls\n'), '\r')
  assert.equal(typedBetween('  ', ' '), '\x7f')
  assert.equal(typedBetween('  a ', '  a. '), ' ')
  assert.equal(typedBetween('  -', '  \u2014'), '-')
  assert.equal(typedBetween('  ', '  \u201chi\u201d'), '"hi"')
  assert.equal(typedBetween('  \u{1f600}', '  '), '\x7f')
})

import assert from 'node:assert/strict'
import test from 'node:test'
import { toOneLine } from './one-line.js'

test('only the first paragraph is kept', () => {
  assert.equal(toOneLine('Done.\n\nMore below.'), 'Done.')
  assert.equal(toOneLine('\n\nDone.\r\nAll green.\n\nMore.'), 'Done. All green.')
})

test('a rule or a table row ends the paragraph', () => {
  for (const rule of ['---', '***', '_____']) assert.equal(toOneLine(`Summary\n${rule}\nrest`), 'Summary')
  assert.equal(toOneLine('Results:\n| a | b |\n| - | - |'), 'Results:')
})

test('markdown marks are removed', () => {
  assert.equal(toOneLine('## The **fix** is `__init__`'), 'The fix is init')
  assert.equal(toOneLine('- one\n* two\n\u2022 three\n1. four'), 'one two three four')
  assert.equal(toOneLine('a   lot\t of    space'), 'a lot of space')
})

test('the cap counts characters as they read', () => {
  const faces = '\u{1F468}\u200D\u{1F469}\u200D\u{1F467}'.repeat(201)
  const cut = toOneLine(faces)
  assert.equal(cut, faces.slice(0, 200 * 8))
  assert.equal(toOneLine('x'.repeat(250)).length, 200)
})

test('nothing gives nothing', () => {
  assert.equal(toOneLine(''), '')
  assert.equal(toOneLine(null), '')
})

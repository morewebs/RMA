import assert from 'node:assert/strict'
import test from 'node:test'
import { changeWord, choiceWord, deletedNames, kindOf, looksLike, mimeOf, mostlyPictures, namesWord, readsAsText, sizeWord, sortRows, splitName, timeWord, visibleRows } from './rows.js'

const file = (name, more = {}) => ({ name, folder: false, size: 1, modified_ms: 1, ...more })
const folder = (name, more = {}) => file(name, { folder: true, ...more })
const names = (rows) => rows.map((row) => row.name)

test('folders come first in every order', () => {
  const rows = [file('b10.txt', { size: 5, modified_ms: 9 }), folder('z'), file('b2.txt', { size: 7, modified_ms: 3 }), folder('a')]
  assert.deepEqual(names(sortRows(rows)), ['a', 'z', 'b2.txt', 'b10.txt'])
  assert.deepEqual(names(sortRows(rows, { down: true })), ['z', 'a', 'b10.txt', 'b2.txt'])
  assert.deepEqual(names(sortRows(rows, { by: 'time' })).slice(2), ['b10.txt', 'b2.txt'])
  assert.deepEqual(names(sortRows(rows, { by: 'size' })).slice(2), ['b2.txt', 'b10.txt'])
})

test('a hidden file shows when it is asked for, or when git calls it changed', () => {
  const rows = [file('a.js'), file('.env', { hidden: true }), file('.npmrc', { hidden: true })]
  assert.deepEqual(names(visibleRows(rows)), ['a.js'])
  assert.deepEqual(names(visibleRows(rows, { hidden: true })), ['a.js', '.env', '.npmrc'])
  assert.deepEqual(names(visibleRows(rows, { changes: { '.env': 'modified' } })), ['a.js', '.env'])
  assert.deepEqual(names(visibleRows(rows, { filter: '.en' })), ['.env'])
  assert.deepEqual(names(visibleRows([file('Tax Rates.ts'), file('tax.ts')], { filter: 'rates tax' })), ['Tax Rates.ts'])
})

test('deleted files are named only while they are gone', () => {
  assert.deepEqual(deletedNames([file('a')], { a: 'deleted', b: 'deleted', c: 'modified' }), ['b'])
  assert.equal(changeWord('untracked'), 'new')
  assert.equal(changeWord('something'), 'changed')
  assert.equal(changeWord(undefined), null)
})

test('sizes and times take the fewest words', () => {
  assert.deepEqual([0, 1023, 1024, 1536, 1024 * 1023.9, 9.9 * 1024 ** 3].map(sizeWord), ['0 B', '1023 B', '1 KB', '1.5 KB', '1 MB', '9.9 GB'])
  const now = new Date(2026, 11, 29, 15, 0).getTime()
  assert.equal(timeWord(now - 5_000, now), 'now')
  assert.equal(timeWord(now - 4 * 60_000, now), '4 min')
  assert.equal(timeWord(now - 2 * 3_600_000, now), '2 h')
  assert.equal(timeWord(new Date(2026, 11, 28, 1, 0).getTime(), now), 'Yesterday')
  assert.match(timeWord(new Date(2025, 2, 3).getTime(), now), /2025/)
  assert.equal(timeWord(0, now), '')
})

test('what a file is decides how it opens', () => {
  assert.equal(kindOf('Photo.PNG'), 'picture')
  assert.equal(kindOf('.gitignore'), 'text')
  assert.equal(readsAsText('Makefile'), true)
  assert.equal(readsAsText('shop.db'), false)
  assert.equal(looksLike('README.md') && looksLike('logo.svg'), true)
  // A page is never given a type that a browser would run.
  assert.equal(mimeOf('page.html'), 'application/octet-stream')
})

test('a folder shows as pictures when nearly all of it is', () => {
  const pictures = ['1.png', '2.png', '3.png', '4.png'].map((name) => file(name))
  assert.equal(mostlyPictures(pictures), true)
  assert.equal(mostlyPictures(pictures.slice(1)), false)
  assert.equal(mostlyPictures([...pictures, file('a.ts'), file('b.ts')]), false)
})

test('a choice is named while its names fit', () => {
  const rows = ['a', 'b', 'c', 'd'].map((name) => file(name))
  assert.equal(namesWord(rows.slice(0, 3)), 'a, b, c')
  assert.equal(namesWord(rows), 'a, b and 2 more')
  assert.equal(choiceWord(rows.slice(0, 1)), 'a')
  assert.equal(choiceWord(rows), '4 items')
})

test('a long name keeps its ending when it is shortened', () => {
  assert.deepEqual(splitName('tax.ts'), ['tax.ts', ''])
  const [head, tail] = splitName('a-report-somebody-exported-final-v2.csv')
  assert.equal(head + tail, 'a-report-somebody-exported-final-v2.csv')
  assert.equal(tail, 'l-v2.csv'.slice(-tail.length))
  assert.ok(tail.endsWith('.csv') && tail.length > 4)
  assert.equal(splitName('a-folder-with-a-long-name.d', true)[1].length, 4)
  // Right to left the two halves would trade places.
  assert.equal(splitName('\u05d0'.repeat(30))[1], '')
})

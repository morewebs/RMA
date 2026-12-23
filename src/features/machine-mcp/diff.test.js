import assert from 'node:assert/strict'
import test from 'node:test'
import { parseDiff } from './diff.js'

const shape = (diff) => parseDiff(diff).map((row) => [row.kind, row.old, row.new, row.text])

test('lines carry the numbers they have on each side', () => {
  assert.deepEqual(shape('--- a/x\n+++ b/x\n@@ -1,3 +1,3 @@\n one\n-two\n+2\n three\n'), [
    ['same', 1, 1, 'one'], ['del', 2, null, 'two'], ['add', null, 2, '2'], ['same', 3, 3, 'three'],
  ])
})

test('a gap stands between parts, and before a part that starts further down', () => {
  assert.deepEqual(shape('@@ -5 +5 @@\n-a\n+b\n@@ -20,1 +20,2 @@ fn main\n c\n+d'), [
    ['gap', null, null, ''], ['del', 5, null, 'a'], ['add', null, 5, 'b'],
    ['gap', null, null, ''], ['same', 20, 20, 'c'], ['add', null, 21, 'd'],
  ])
})

test('changed lines that look like headers are still changed lines', () => {
  assert.deepEqual(shape('--- a\n+++ b\n@@ -1,2 +1,2 @@\n--- old rule\n+++ new rule\n same'), [
    ['del', 1, null, '-- old rule'], ['add', null, 1, '++ new rule'], ['same', 2, 2, 'same'],
  ])
})

test('new files, Windows line endings, blank lines and a missing last line break', () => {
  assert.deepEqual(shape('--- /dev/null\n+++ b\n@@ -0,0 +1,2 @@\n+a\r\n+\n\\ No newline at end of file'), [
    ['add', null, 1, 'a'], ['add', null, 2, ''], ['note', null, null, 'No line break at the end of the file'],
  ])
  assert.deepEqual(shape('@@ -1,3 +1,3 @@\n a\n\n-b\n+c')[1], ['same', 2, 2, ''])
  assert.deepEqual([parseDiff(''), parseDiff(null), parseDiff('Binary files differ')], [[], [], []])
})

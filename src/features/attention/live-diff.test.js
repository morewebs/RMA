import assert from 'node:assert/strict'
import test from 'node:test'
import { createDiffRing, fileDiff, lineRows } from './live-diff.js'

const edit = (old_string, new_string) => fileDiff('Edit', { file_path: 'a.js', old_string, new_string })
const counts = (diff) => [diff.added, diff.removed]
const marks = (diff) => diff.hunks.flat().map((row) => ({ same: ' ', add: '+', del: '-' })[row.kind] + row.text)
const block = (n, prefix = 'l') => Array.from({ length: n }, (_, i) => `${prefix}${i}`).join('\n')

test('inserts, deletions, replacements and moves', () => {
  assert.deepEqual(marks(edit('a\nc', 'a\nb\nc')), [' a', '+b', ' c'])
  assert.deepEqual(marks(edit('a\nb\nc', 'a\nc')), [' a', '-b', ' c'])
  assert.deepEqual(marks(edit('a\nb\nc', 'a\nx\nc')), [' a', '-b', '+x', ' c'])
  assert.deepEqual(counts(edit('a\nb\nc', 'b\nc\na')), [1, 1])
})

test('line endings and a trailing newline add no lines', () => {
  assert.equal(edit('a\r\nb\r\n', 'a\nb'), null)
  assert.deepEqual(counts(edit('a\n', 'a\nb\n')), [1, 0])
})

test('a multiple edit sums its parts and a write is all new', () => {
  const multi = fileDiff('MultiEdit', { file_path: 'a', edits: [{ old_string: 'a', new_string: 'b' }, { old_string: '', new_string: 'c\nd' }] })
  assert.deepEqual(counts(multi), [3, 1])
  assert.equal(multi.hunks.length, 2)
  const write = fileDiff('Write', { file_path: 'n', content: 'one\ntwo\n' })
  assert.deepEqual([write.added, write.removed, write.isNewFile], [2, 0, true])
})

test('nothing changed, or nothing given, makes no diff', () => {
  assert.equal(edit('', ''), null)
  assert.equal(edit('same', 'same'), null)
  assert.equal(fileDiff('Read', { file_path: 'a' }), null)
  assert.equal(fileDiff('Write', { file_path: 'a', content: '' }), null)
})

test('each limit keeps the counts and drops the lines', () => {
  const bytes = edit('x'.repeat(200 * 1024), 'y')
  const lines = edit(block(3999), 'z\nz2')
  const cells = edit(block(1001), block(1000, 'm'))
  for (const diff of [bytes, lines, cells]) {
    assert.equal(diff.tooLarge, true)
    assert.equal(diff.hunks.length, 0)
  }
  assert.deepEqual(counts(cells), [1000, 1001])
  assert.equal(edit(block(1000), block(1000, 'm')).tooLarge, false)
  const write = fileDiff('Write', { file_path: 'w', content: block(4001) })
  assert.deepEqual([write.added, write.tooLarge], [4001, true])
  const blank = edit(`k\n\n${'x'.repeat(200 * 1024)}`, 'k\n\nnew\n\n')
  assert.deepEqual(counts(blank), [1, 1])
})

test('hunks keep three lines of context and merge when they touch', () => {
  const apart = (gap) => {
    const middle = block(gap, 's')
    return edit(`a\n${middle}\nb`, `A\n${middle}\nB`).hunks.length
  }
  assert.equal(apart(6), 1)
  assert.equal(apart(7), 2)
  assert.equal(lineRows('a', 'a').length, 1)
})

test('a chat keeps its last 50 diffs for an hour after the newest', () => {
  const timers = new Map()
  let id = 0
  const ring = createDiffRing({
    setTimer: (fn, ms) => (timers.set(++id, { fn, ms }), id),
    clearTimer: (timer) => timers.delete(timer),
  })
  for (let i = 0; i < 51; i++) ring.push('c', { id: i })
  assert.equal(ring.size('c'), 50)
  assert.equal(ring.find('c', 0), null)
  assert.equal(ring.latest('c').id, 50)
  assert.equal(timers.size, 1, 'each push re-arms the one timer')
  const [{ fn, ms }] = timers.values()
  assert.equal(ms, 3_600_000)
  fn()
  assert.equal(ring.latest('c'), null)
  ring.push('d', { id: 1 })
  ring.clear('d')
  assert.equal(ring.size('d'), 0)
})

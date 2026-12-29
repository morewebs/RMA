import assert from 'node:assert/strict'
import test from 'node:test'
import {
  addAnnotation,
  annotationsForRow,
  buildHunkExcerpt,
  clearAnnotations,
  countAnnotations,
  deliverAnnotationsToChat,
  formatAnnotationsMarkdown,
  formatLineAnchor,
  groupAnnotationsByFile,
  loadAnnotations,
  mergeAnnotationsIntoDraft,
  numberDiffRows,
  removeAnnotation,
  saveAnnotations,
  updateAnnotation,
} from './diff-annotations.js'
import { editRows } from './diff.js'
import { createDraftStore } from './composer-drafts.js'

function memoryStorage() {
  const map = new Map()
  return {
    getItem: (key) => (map.has(key) ? map.get(key) : null),
    setItem: (key, value) => map.set(key, String(value)),
    removeItem: (key) => map.delete(key),
  }
}

test('numberDiffRows assigns 1-based line numbers only where a side exists', () => {
  const rows = editRows('a\nb\nc', 'a\nx\ny\nc')
  const numbered = numberDiffRows(rows)
  assert.deepEqual(
    numbered.map((r) => [r.leftLine, r.rightLine]),
    [
      [1, 1],
      [2, 2],
      [null, 3],
      [3, 4],
    ],
  )
})

test('buildHunkExcerpt formats unified diff lines with surrounding context', () => {
  const rows = numberDiffRows(editRows('first\nold line\nlast', 'first\nnew line\nlast'))
  const excerpt = buildHunkExcerpt(rows, 1, 1, 1)
  assert.equal(excerpt, '  first\n- old line\n+ new line\n  last')
})

test('formatLineAnchor handles single lines, ranges, and reversed bounds', () => {
  assert.equal(formatLineAnchor('src/App.jsx', 12), 'src/App.jsx:L12')
  assert.equal(formatLineAnchor('src/App.jsx', 12, 12), 'src/App.jsx:L12')
  assert.equal(formatLineAnchor('src/App.jsx', 12, 18), 'src/App.jsx:L12-L18')
  assert.equal(formatLineAnchor('src/App.jsx', 18, 12), 'src/App.jsx:L12-L18')
})

test('add, edit, remove, and clear annotations immutably and reject blank drafts', () => {
  let list = []
  assert.equal(addAnnotation(list, { filePath: 'src/a.js', startLine: 3, body: '   ' }), list)
  assert.equal(addAnnotation(list, { filePath: '', startLine: 3, body: 'note' }), list)

  list = addAnnotation(
    list,
    { filePath: 'src\\a.js', startLine: 9, endLine: 5, side: 'right', hunkExcerpt: '+ x = 1', body: '  Name this clearly  ' },
    { now: 100, id: 'a1' },
  )
  assert.equal(list.length, 1)
  assert.equal(list[0].fileKey, 'src/a.js')
  assert.equal(list[0].startLine, 5)
  assert.equal(list[0].endLine, 9)
  assert.equal(list[0].body, 'Name this clearly')

  // Blank edit is ignored.
  assert.equal(updateAnnotation(list, 'a1', { body: '   ' }), list)

  const edited = updateAnnotation(list, 'a1', { body: 'Use retryCount instead', endLine: 11 }, { now: 200 })
  assert.notEqual(edited, list)
  assert.equal(edited[0].body, 'Use retryCount instead')
  assert.equal(edited[0].endLine, 11)
  assert.equal(edited[0].updatedAt, 200)
  assert.equal(list[0].body, 'Name this clearly')

  const withSecond = addAnnotation(
    edited,
    { filePath: 'src/b.js', startLine: 2, side: 'left', body: 'Keep null guard' },
    { now: 300, id: 'b1' },
  )
  assert.equal(countAnnotations(withSecond), 2)
  assert.equal(countAnnotations(withSecond, './src/a.js'), 1)

  const clearedOneFile = clearAnnotations(withSecond, 'src/a.js')
  assert.deepEqual(clearedOneFile.map((item) => item.id), ['b1'])
  assert.deepEqual(removeAnnotation(clearedOneFile, 'b1'), [])
  assert.deepEqual(clearAnnotations(withSecond), [])
})

test('groupAnnotationsByFile sorts files and lines deterministically and annotationsForRow anchors at endLine', () => {
  let list = []
  list = addAnnotation(list, { filePath: 'src/z.js', startLine: 4, body: 'z comment' }, { now: 1, id: '1' })
  list = addAnnotation(list, { filePath: 'src/a.js', startLine: 10, endLine: 14, side: 'right', body: 'range' }, { now: 2, id: '2' })
  list = addAnnotation(list, { filePath: 'src/a.js', startLine: 2, side: 'left', body: 'old line' }, { now: 3, id: '3' })
  list = addAnnotation(list, { filePath: './src/a.js', startLine: 2, side: 'right', body: 'new line' }, { now: 4, id: '4' })

  const groups = groupAnnotationsByFile(list)
  assert.deepEqual(groups.map((g) => g.fileKey), ['src/a.js', 'src/z.js'])
  assert.deepEqual(groups[0].items.map((i) => i.id), ['3', '4', '2'])

  assert.deepEqual(annotationsForRow(list, 'src/a.js', 0, null, 10).map((i) => i.id), [])
  assert.deepEqual(annotationsForRow(list, 'src/a.js', 0, null, 14).map((i) => i.id), ['2'])
  assert.deepEqual(annotationsForRow(list, 'src/a.js', 0, 2, 2).map((i) => i.id), ['3', '4'])
})

test('formatAnnotationsMarkdown renders exact anchors, old-side marker, and safe backtick fences', () => {
  assert.equal(formatAnnotationsMarkdown([]), '')
  let list = []
  list = addAnnotation(
    list,
    {
      filePath: 'docs/guide.md',
      startLine: 12,
      endLine: 18,
      side: 'right',
      hunkExcerpt: '+ ```js\n+ run()\n+ ```',
      body: 'Specify the shell name.',
    },
    { now: 10, id: 'm1' },
  )
  list = addAnnotation(
    list,
    {
      filePath: 'src/auth.js',
      startLine: 7,
      side: 'left',
      hunkExcerpt: '- return null',
      body: 'Preserve the fallback return.',
    },
    { now: 20, id: 'm2' },
  )

  const md = formatAnnotationsMarkdown(list)
  assert.match(md, /\(2 comments across 2 files\)/)
  assert.match(md, /### `docs\/guide\.md`/)
  assert.match(md, /- \*\*`docs\/guide\.md:L12-L18`\*\*/)
  assert.match(md, /````diff/)
  assert.match(md, /- \*\*`src\/auth\.js:L7`\*\* \(old side\)/)
  assert.match(md, /```diff\n  - return null\n  ```/)
  assert.equal(md.includes('\u2014'), false, 'no em dashes in generated prompt text')
})

test('mergeAnnotationsIntoDraft preserves existing unsaved draft and avoids double-appending', () => {
  const note = 'Please review:\n- `a.js:L1`'
  assert.equal(mergeAnnotationsIntoDraft('', note), note)
  assert.equal(mergeAnnotationsIntoDraft('Also check tests.', note), `Also check tests.\n\n${note}`)
  assert.equal(mergeAnnotationsIntoDraft(note, note), note)
  assert.equal(
    mergeAnnotationsIntoDraft(`Also check tests.\n\n${note}`, note),
    `Also check tests.\n\n${note}`,
  )
})

test('deliverAnnotationsToChat uses matching scoped inserter first and falls back to draft store', () => {
  const drafts = createDraftStore(memoryStorage())
  drafts.write('chat-1::pane-2', 'Existing note')
  const inserted = []

  const ok = deliverAnnotationsToChat('chat-1', 'Review block', {
    inserterKey: () => 'chat-1::pane-2',
    insertToComposer: (text) => {
      inserted.push(text)
      drafts.write('chat-1::pane-2', (prev) => `${prev}\n\n${text}`)
      return true
    },
    drafts,
  })
  assert.equal(ok, true)
  assert.deepEqual(inserted, ['Review block'])
  assert.equal(drafts.read('chat-1::pane-2'), 'Existing note\n\nReview block')

  // When another chat holds the live inserter, write directly to chat-2's draft key.
  drafts.write('chat-2', 'Keep this text')
  const fallbackOk = deliverAnnotationsToChat('chat-2', 'Second block', {
    inserterKey: () => 'chat-1::pane-2',
    insertToComposer: () => {
      throw new Error('must not insert into a different chat')
    },
    drafts,
  })
  assert.equal(fallbackOk, true)
  assert.equal(drafts.read('chat-2'), 'Keep this text\n\nSecond block')
})

test('loadAnnotations and saveAnnotations tolerate malformed or missing storage', () => {
  const storage = memoryStorage()
  storage.setItem('openremote-diff-annotations:c1', '{bad json')
  assert.deepEqual(loadAnnotations('c1', storage), [])

  const items = addAnnotation([], { filePath: 'src/x.js', startLine: 4, body: 'Check error path' }, { now: 5, id: 'x1' })
  assert.equal(saveAnnotations('c1', items, storage), true)
  assert.equal(loadAnnotations('c1', storage).length, 1)
  assert.equal(loadAnnotations('c1', storage)[0].body, 'Check error path')

  assert.equal(saveAnnotations('c1', [], storage), true)
  assert.equal(storage.getItem('openremote-diff-annotations:c1'), null)
})

test('deliverAnnotationsToChat leaves room for the words that follow', () => {
  const drafts = createDraftStore(memoryStorage())
  const inserted = []
  const live = { inserterKey: () => 'chat-1', insertToComposer: (text) => { inserted.push(text); return true }, drafts, after: ' ' }
  assert.equal(deliverAnnotationsToChat('chat-1', '`tax.ts`', live), true)
  assert.deepEqual(inserted, ['`tax.ts` '])
  deliverAnnotationsToChat('chat-2', '`tax.ts`', { inserterKey: () => null, insertToComposer: () => false, drafts, after: ' ' })
  assert.equal(drafts.read('chat-2'), '`tax.ts` ')
})

import assert from 'node:assert/strict'
import { test } from 'node:test'
import { MAX_FILES, turnChanges } from './changes.js'

const edit = (path, before, after, extra = {}) => ({
  kind: 'tool', name: 'Edit', input: { file_path: path, old_string: before, new_string: after }, result: 'ok', ...extra,
})
const you = { kind: 'message', role: 'user', text: 'go' }

test('only this turn is counted, newest first, and a file edited twice is one file', () => {
  const chat = { timeline: [edit('old.js', 'a', 'b'), you, edit('a.js', 'x', 'y\nz'), { kind: 'tool', name: 'Bash', input: { command: 'ls' } }, edit('a.js', 'q', 'r')] }
  const { added, removed, files, list } = turnChanges(chat)
  assert.deepEqual([added, removed, files], [3, 2, 1])
  assert.deepEqual(list.map((file) => file.added), [1, 2])
})

test('a refused edit changed nothing, and no turn has no changes', () => {
  assert.equal(turnChanges({ timeline: [you, edit('a.js', 'x', 'y', { state: 'failed' })] }).files, 0)
  assert.deepEqual(turnChanges(null), { added: 0, removed: 0, files: 0, list: [] })
})

test('a long turn keeps its totals and lists the newest', () => {
  const chat = { timeline: [you, ...Array.from({ length: 20 }, (_, i) => edit(`f${i}.js`, 'a', 'b'))] }
  const { files, list } = turnChanges(chat)
  assert.deepEqual([files, list.length, list[0].name], [20, MAX_FILES, 'f19.js'])
})

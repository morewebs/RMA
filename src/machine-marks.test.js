import assert from 'node:assert/strict'
import test from 'node:test'
import { machineMarks } from './machine-marks.js'

const marks = (...names) => [...machineMarks(names.map((name, i) => ({ id: `m${i}`, name })))].sort().map(([, mark]) => mark)

test('a computer is two characters of its name', () => {
  assert.deepEqual(marks('Studio server', 'laptop', 'vps-1', 'vps-2', 'My old big box'), ['SS', 'LA', 'V1', 'V2', 'MB'])
  assert.deepEqual(marks('سرور خانه', ''), ['سخ', '?'])
})

test('two that would read the same are told apart, whatever order they come in', () => {
  assert.deepEqual(marks('Studio server', 'Second spare'), ['S2', 'S1'])
  assert.deepEqual(marks('Second spare', 'Studio server'), ['S1', 'S2'])
  assert.deepEqual(marks('S 1', 'Studio server', 'Second spare'), ['S1', 'S3', 'S2'])
  assert.equal(new Set(marks('box', 'box', 'box')).size, 3)
})

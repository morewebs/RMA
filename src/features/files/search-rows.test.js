import assert from 'node:assert/strict'
import test from 'node:test'
import { fileRows } from './search-rows.js'

const at = { chat: 'c1', machine: 'm1', path: '/srv/shop' }
const found = (...paths) => ({ matches: paths.map((path) => ({ path, folder: false })), more: false })

test('a found file opens by its full path, on its machine and in its chat', () => {
  const [row] = fileRows(found('src/tax.ts'), 'tax', at, 8)
  assert.equal(row.name, 'tax.ts')
  assert.equal(row.sub, 'src')
  assert.deepEqual(row.run, { file: { chat: 'c1', machine: 'm1', path: '/srv/shop/src/tax.ts' } })
})

test('a path of a Windows machine keeps its own slashes', () => {
  const [row] = fileRows(found('src/tax.ts'), 'tax', { ...at, path: 'C:\\shop' }, 8)
  assert.equal(row.run.file.path, 'C:\\shop\\src\\tax.ts')
})

test('rows of the last answer that the new words do not fit are gone at once', () => {
  assert.deepEqual(fileRows(found('tax.ts', 'tab.ts'), 'tax', at, 8).map(({ name }) => name), ['tax.ts'])
  assert.deepEqual(fileRows(null, 'tax', at, 8), [])
})

test('a long answer says how many it leaves out', () => {
  const rows = fileRows(found('a1', 'a2', 'a3'), 'a', at, 2)
  assert.equal(rows.length, 3)
  assert.equal(rows[2].name, 'and 1 more')
  assert.equal(rows[2].run, null)
})

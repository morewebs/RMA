import assert from 'node:assert/strict'
import test from 'node:test'
import { dropIntoChat } from './drop.js'

test("dropped files join that chat's composer and open it, sending nothing", () => {
  const did = []
  const ran = dropIntoChat({ id: 'c' }, [{ name: 'a.png' }], {
    images: false,
    take: (key, files, options) => { did.push(['take', key, files.length, options.images]) },
    open: (id) => did.push(['open', id]),
  })
  assert.equal(ran, true)
  assert.deepEqual(did, [['take', 'c', 1, false], ['open', 'c']])
})

test('a drag with no files does nothing', () => {
  assert.equal(dropIntoChat({ id: 'c' }, [], { take: assert.fail, open: assert.fail }), false)
})

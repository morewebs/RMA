import assert from 'node:assert/strict'
import test from 'node:test'
import { createLastProject } from './last-project.js'

const memory = () => {
  const kept = new Map()
  return { getItem: (key) => kept.get(key) ?? null, setItem: (key, value) => kept.set(key, value) }
}

test('a project is named only while it is the one that was shown last', () => {
  const storage = memory()
  const last = createLastProject(() => storage)
  assert.equal(last.nameOf('atlas'), null)
  last.remember({ id: 'atlas', name: 'Atlas' })
  assert.equal(last.nameOf('atlas'), 'Atlas')
  assert.equal(last.nameOf('website'), null, 'never the name of another project')
  assert.equal(last.nameOf(null), null)
  last.remember({ id: 'atlas', name: 'Atlas 2' })
  assert.equal(last.nameOf('atlas'), 'Atlas 2')
})

test('a damaged record or no storage names nothing', () => {
  const storage = memory()
  storage.setItem('openremote-new-chat-project', '{"id":"atlas"}')
  assert.equal(createLastProject(() => storage).nameOf('atlas'), null)
  const denied = createLastProject(() => { throw new Error('denied') })
  denied.remember({ id: 'atlas', name: 'Atlas' })
  assert.equal(denied.nameOf('atlas'), null)
})

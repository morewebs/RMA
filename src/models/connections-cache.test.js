import assert from 'node:assert/strict'
import test from 'node:test'
import { NEEDS_NEWER_RMA, connectionsProblem, createConnectionsCache, readConnections } from './connections-cache.js'

const answer = (...ids) => ({
  connections: ids.map((id) => ({ id, name: id })),
  chatgpt_sharing: { on: true, reason: null },
})
const later = () => {
  let resolve
  let reject
  const promise = new Promise((yes, no) => { resolve = yes; reject = no })
  return { promise, resolve, reject }
}

test('an answer without a list is a failure, and sharing needs an explicit yes', () => {
  assert.throws(() => readConnections({}), /did not return its models/)
  assert.throws(() => readConnections(null), /did not return its models/)
  assert.deepEqual(readConnections({ connections: [] }).chatgptSharing, { on: false, reason: null })
})

test('a machine is read once and two askers share the read', async () => {
  const cache = createConnectionsCache()
  let reads = 0
  const read = async () => { reads += 1; return answer('a') }
  const [one, two] = await Promise.all([cache.get('m', read), cache.get('m', read)])
  assert.equal(one, two)
  await cache.get('m', read)
  assert.equal(reads, 1)
  await cache.get('other', read)
  assert.equal(reads, 2)
})

test('a failed read rejects, is remembered, and is asked again', async () => {
  const cache = createConnectionsCache()
  await assert.rejects(cache.get('m', async () => { throw new Error('gone') }), /gone/)
  assert.match(cache.entry('m').error.message, /gone/)
  assert.equal(cache.entry('m').connections, null)
  assert.equal((await cache.get('m', async () => answer('a'))).length, 1)
  assert.equal(cache.entry('m').error, null)
})

test('a failed refresh keeps the last good list beside the error', async () => {
  const cache = createConnectionsCache()
  await cache.get('m', async () => answer('a'))
  await assert.rejects(cache.refresh('m', async () => { throw new Error('offline') }))
  assert.equal(cache.entry('m').connections.length, 1)
  assert.match(cache.entry('m').error.message, /offline/)
})

test('a late answer never replaces a newer one', async () => {
  const cache = createConnectionsCache()
  const slow = later()
  const first = cache.refresh('m', () => slow.promise)
  await cache.refresh('m', async () => answer('new'))
  slow.resolve(answer('old'))
  await first
  assert.equal(cache.entry('m').connections[0].id, 'new')
})

test('a saved connection lands at once and outlives a read sent before it', async () => {
  const cache = createConnectionsCache()
  await cache.get('m', async () => answer('a'))
  const slow = later()
  const read = cache.refresh('m', () => slow.promise)
  cache.apply('m', { id: 'a', name: 'renamed' })
  cache.apply('m', { id: 'b', name: 'added' })
  slow.resolve(answer('a'))
  await read
  assert.deepEqual(cache.entry('m').connections.map((entry) => entry.name), ['renamed', 'added'])
})

test('a change the daemon announces reads only a list somebody asked for', async () => {
  const cache = createConnectionsCache()
  let reads = 0
  const read = async () => { reads += 1; return answer('a', 'b') }
  cache.changed('m', read)
  assert.equal(reads, 0)
  await cache.get('m', async () => answer('a'))
  cache.changed('m', read)
  await new Promise((resolve) => setImmediate(resolve))
  assert.equal(reads, 1)
  assert.equal(cache.entry('m').connections.length, 2)
  // A failed one is kept beside the list and thrown at nobody.
  cache.changed('m', async () => { throw new Error('gone') })
  await new Promise((resolve) => setImmediate(resolve))
  assert.equal(cache.entry('m').connections.length, 2)
  assert.ok(cache.entry('m').error)
})

test('an older RMA is named instead of answered with a bare 404', async () => {
  const cache = createConnectionsCache()
  const missing = Object.assign(new Error('HTTP 404'), { status: 404 })
  await assert.rejects(cache.get('m', async () => { throw missing }), (err) => {
    assert.equal(err.code, NEEDS_NEWER_RMA)
    assert.equal(connectionsProblem(err), 'Update RMA on this machine to use Models.')
    return true
  })
})

test('clearing drops what another daemon was still answering', async () => {
  const cache = createConnectionsCache()
  const slow = later()
  const read = cache.get('m', () => slow.promise)
  cache.clear()
  slow.resolve(answer('a'))
  await read
  assert.equal(cache.entry('m').connections, null)
})

import assert from 'node:assert/strict'
import test from 'node:test'
import { createChatPageCache } from './chat-page-cache.js'

const page = (seq) => ({ events: [{ seq }] })
const warm = { warm: true }

test('retains a bounded first page per executor and consumes it on open', async () => {
  const cache = createChatPageCache(1)
  await cache.read('first', 'chat', () => page(0), warm)
  await cache.read('second', 'chat', () => page(1), warm)
  assert.deepEqual(await cache.read('first', 'chat', () => page(2)), page(2), 'different executors cannot share a page')
  assert.deepEqual(await cache.read('second', 'chat', () => page(3)), page(1), 'one prefetched page is retained')
  assert.deepEqual(await cache.read('second', 'chat', () => page(4)), page(4), 'once consumed, a new read is fresh')
})

test('retries empty and failed reads', async () => {
  const cache = createChatPageCache()
  await cache.read('machine', 'chat', () => ({ events: [] }), warm)
  await assert.rejects(cache.read('machine', 'chat', () => { throw new Error('offline') }, warm), /offline/)
  assert.deepEqual(await cache.read('machine', 'chat', () => page(1)), page(1))
})

test('dropping a chat does not let a pending preload refill the cache', async () => {
  const cache = createChatPageCache()
  let finish
  const stale = cache.read('machine', 'chat', () => new Promise((resolve) => { finish = resolve }), warm)
  await Promise.resolve()
  cache.drop('machine', 'chat')
  await cache.read('machine', 'chat', () => page(1), warm)
  finish(page(0))
  await stale
  assert.deepEqual(await cache.read('machine', 'chat', () => page(2)), page(1))
})

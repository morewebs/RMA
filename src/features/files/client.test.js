import assert from 'node:assert/strict'
import test from 'node:test'
import { fileProblem, filesClient, isAway, readWhole, tooOld } from './client.js'

const answer = (status, code, message = 'said') => Object.assign(new Error(message), { status, ...(code ? { code } : {}) })

test('an older machine is told from a file that is not there', () => {
  assert.equal(tooOld(answer(404)), true)
  assert.equal(tooOld(answer(403, null, 'This is not available to your other devices.')), true)
  assert.equal(tooOld(answer(403, null, 'Remote control is off.')), false)
  assert.equal(tooOld(answer(404, 'missing')), false)
})

test('only a machine that did not answer is asked again', () => {
  assert.equal(isAway(new TypeError('Failed to fetch')), true)
  assert.equal(isAway(answer(503)), true)
  assert.equal(isAway(answer(409, 'exists')), false)
  assert.equal(isAway(answer(500, 'failed')), false)
  assert.equal(isAway(new DOMException('gone', 'NotReadableError')), false)
})

test("the machine's own sentence about a file is shown as it is", () => {
  assert.equal(fileProblem(answer(409, 'exists', '“a.txt” is already there.')), '“a.txt” is already there.')
  assert.notEqual(fileProblem(new TypeError('Failed to fetch')), 'Failed to fetch')
  assert.equal(fileProblem(new TypeError('Failed to fetch'), 'gpu-box'), 'gpu-box does not answer.')
  assert.equal(fileProblem(new TypeError('Failed to fetch'), 'this computer'), 'This computer does not answer.')
})

test('long work is followed to its end', async () => {
  const calls = []
  const api = {
    async call(method, path, body) {
      calls.push([method, path])
      if (method === 'POST') { assert.deepEqual(body, { paths: ['/a'], folder: '/b' }); return { done: false, work: 'w1', files: 1 } }
      return { done: true, paths: ['/b/a'] }
    },
  }
  const heard = []
  const done = await filesClient(api).copy(['/a'], '/b', { onProgress: (at) => heard.push(at.files) })
  assert.deepEqual(done.paths, ['/b/a'])
  assert.deepEqual(heard, [1])
  assert.deepEqual(calls, [['POST', '/machine/files/copy'], ['GET', '/machine/files/work/w1']])
})

test('stopping long work stops it on the machine', async () => {
  const calls = []
  const stop = new AbortController()
  const api = { call: async (method, path) => { calls.push([method, path]); return { done: false, work: 'w1' } } }
  const going = filesClient(api).remove(['/a'], false, { signal: stop.signal, onProgress: () => queueMicrotask(() => stop.abort()) })
  await assert.rejects(going, { name: 'AbortError' })
  assert.deepEqual(calls.at(-1), ['DELETE', '/machine/files/work/w1'])
})

test('a path is sent whole, whatever is in it', async () => {
  let asked
  await filesClient({ call: async (_method, path) => { asked = path; return {} } }).list('/srv/a&b #1')
  assert.equal(new URLSearchParams(asked.split('?')[1]).get('path'), '/srv/a&b #1')
})

test('a file that ends early is not taken for a whole one', async () => {
  const parts = [new Uint8Array(3), new Uint8Array(0)]
  await assert.rejects(readWhole({ read: async () => parts.shift() }, { path: '/a', size: 5 }), /ended early/)
})

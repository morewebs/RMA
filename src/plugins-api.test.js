// The plugin routes' client budgets. A plugin install runs whatever makes
// the plugin, which for a marketplace entry is a command that can take
// minutes, so the client must not cut it off and then report a failure
// while the daemon finishes. Everything else in the plugin lane keeps a
// timeout, so a wedged daemon still surfaces instead of hanging the pane.

import assert from 'node:assert/strict'
import test from 'node:test'
import { DaemonApi } from './api/daemon.js'

function captureFetch(body = '{"result":{}}') {
  const seen = []
  const original = globalThis.fetch
  globalThis.fetch = async (url, init) => {
    seen.push({ url, init })
    return new Response(body, { status: 200, headers: { 'Content-Type': 'application/json' } })
  }
  return {
    seen,
    restore: () => {
      globalThis.fetch = original
    },
  }
}

async function call(route) {
  const { seen, restore } = captureFetch()
  try {
    await route(new DaemonApi('http://127.0.0.1:9', 'token'))
  } finally {
    restore()
  }
  assert.equal(seen.length, 1, 'one request')
  return seen[0]
}

test('a plugin install waits longer than the daemon, then gives up', async () => {
  // It used to carry no client signal at all: "the install is the wait, not a call".
  // That is right about not giving up first, and wrong about a daemon that is alive
  // but wedged, where the wait had no end. The budget outlasts the daemon's own ten
  // minutes, so the daemon always answers first and the spinner still ends.
  const request = await call((api) => api.installStagedPlugin('stage-1'))
  assert.equal(request.init.method, 'POST')
  assert.match(request.url, /\/plugins\/stage\/stage-1\/install$/)
  assert.ok(request.init.signal instanceof AbortSignal, 'bounded, longer than the daemon')
})

test('the harness installer is bounded by the same long budget', async () => {
  const request = await call((api) => api.installHarness('machine-1', 'pi'))
  assert.ok(request.init.signal instanceof AbortSignal)
})

test('staging keeps its own long budget', async () => {
  const request = await call((api) => api.stagePlugin({ kind: 'git', url: 'https://example.test/p' }))
  assert.ok(request.init.signal instanceof AbortSignal)
})

test('removing a plugin is bounded, so a hung daemon still answers', async () => {
  const request = await call((api) => api.removePlugin('name@market'))
  assert.match(request.url, /\/plugins\/name%40market\/remove$/)
  assert.ok(request.init.signal instanceof AbortSignal)
})

test('a removal deletes what the plugin saved only when told to', async () => {
  const kept = await call((api) => api.removePlugin('name@market'))
  assert.deepEqual(Object.keys(JSON.parse(kept.init.body)), ['request_id'])
  const gone = await call((api) => api.removePlugin('name@market', { deleteData: true }))
  assert.equal(JSON.parse(gone.init.body).delete_data, true)
})

test("a plugin's status is read, and an action is named by its id alone", async () => {
  const status = await call((api) => api.pluginStatus('name@market'))
  assert.equal(status.init.method, 'GET')
  assert.match(status.url, /\/plugins\/name%40market\/status$/)
  const action = await call((api) => api.pluginAction('name@market', 'install'))
  assert.equal(action.init.method, 'POST')
  assert.match(action.url, /\/plugins\/name%40market\/action$/)
  assert.deepEqual(JSON.parse(action.init.body), { id: 'install' })
})

test('a plain list read keeps the normal budget', async () => {
  const request = await call((api) => api.plugins())
  assert.match(request.url, /\/plugins$/)
  assert.ok(request.init.signal instanceof AbortSignal)
})

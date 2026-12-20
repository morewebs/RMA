// The web client's one routing rule: a machine id is not a `/devices/{id}`
// prefix. The desktop daemon forwards a peer request under that prefix because
// it is asking another daemon; the browser's peer fetch already carries the
// path to the machine, so the client must start at the root.

import assert from 'node:assert/strict'
import test from 'node:test'
import { offlineWebApi, webApi } from './webapi.js'
import { PEER_ORIGIN } from './transport.js'

function fakePeer() {
  const calls = []
  return {
    calls,
    fetchFor(machineId) {
      return async (url, init) => {
        calls.push({ machineId, url, method: init?.method })
        return new Response(JSON.stringify({ ok: true }), {
          status: 200,
          headers: { 'content-type': 'application/json' },
        })
      }
    },
  }
}

test('a web client calls the machine at the peer root, never under /devices', async () => {
  const peer = fakePeer()
  const api = webApi(peer, 'machine-1')
  assert.equal(api.url, PEER_ORIGIN)
  assert.equal(api.prefix, '')
  await api.call('GET', '/sync/summary')
  assert.equal(peer.calls.length, 1)
  assert.equal(peer.calls[0].machineId, 'machine-1')
  assert.equal(peer.calls[0].url, `${PEER_ORIGIN}/sync/summary`)
  assert.ok(!peer.calls[0].url.includes('/devices/'))
})

test('a client without a machine refuses instead of asking some default', () => {
  const peer = fakePeer()
  assert.throws(() => webApi(peer, null), /machine/)
})

test('api.device(otherId) switches to that peer directly without a /devices prefix', async () => {
  const peer = fakePeer()
  const api = webApi(peer, 'machine-1')
  assert.equal(api.device(null), api)
  assert.equal(api.device('machine-1'), api)
  const other = api.device('machine-2')
  await other.call('GET', '/plugins')
  assert.equal(peer.calls.length, 1)
  assert.equal(peer.calls[0].machineId, 'machine-2')
  assert.equal(peer.calls[0].url, `${PEER_ORIGIN}/plugins`)
})

test('offlineWebApi exposes the full DaemonApi surface with ready=false and rejects cleanly', async () => {
  const peer = fakePeer()
  const api = offlineWebApi(peer)
  assert.equal(api.ready, false)
  assert.equal(typeof api.agentSettings, 'function')
  assert.equal(typeof api.diagnostics, 'function')
  assert.equal(typeof api.listAcpHarnesses, 'function')
  await assert.rejects(() => api.agentSettings(), /No computer is online/)
  const remote = api.device('machine-3')
  await remote.call('GET', '/plugins')
  assert.equal(peer.calls[0].machineId, 'machine-3')
})

test('an explicitly scoped API never switches to another device', async () => {
  const peer = fakePeer()
  const api = webApi(peer, 'atlas', { locked: true })
  assert.equal(api.device('atlas'), api)
  await assert.rejects(api.device('studio').call('GET', '/plugins'))
  assert.equal(peer.calls.length, 0)
})

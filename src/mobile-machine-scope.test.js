// Remote machine scope tests: ensure scoping a DaemonApi instance for a remote
// target on mobile preserves DaemonApi.prototype methods, getters, and device()
// routing instead of stripping the prototype with an object spread.

import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import { DaemonApi } from './api/daemon.js'

const scopeSource = readFileSync(new URL('./MobileMachineScope.jsx', import.meta.url), 'utf8')
const appSource = readFileSync(new URL('./App.jsx', import.meta.url), 'utf8')

// Import only the pure helper? MobileMachineScope.jsx imports CSS + JSX, so we
// test the exact contract via a helper mirror check AND verify the source keeps
// Object.create(Object.getPrototypeOf(base)) instead of object spread.
function extractScopeRemoteApi() {
  const match = scopeSource.match(/export function scopeRemoteApi\([\s\S]*?\n\}/)
  assert.ok(match, 'scopeRemoteApi must be exported from MobileMachineScope.jsx')
  const body = match[0].replace(/^export /, '')
  return new Function(`${body}; return scopeRemoteApi;`)()
}

test('scopeRemoteApi preserves DaemonApi prototype methods, ready getter, and remote prefix', async () => {
  const scopeRemoteApi = extractScopeRemoteApi()
  const calls = []
  const fakeFetch = async (url, init) => {
    calls.push({ url, method: init?.method })
    return {
      ok: true,
      status: 200,
      text: async () => JSON.stringify(url.endsWith('/projects') ? [] : { ok: true }),
    }
  }
  const root = new DaemonApi('http://127.0.0.1:4242', 'tok-123', '', fakeFetch)
  const remoteBase = root.device('pc-1')
  const scoped = scopeRemoteApi(remoteBase, 'pc-1', (id) => root.device(id))

  assert.equal(scoped.ready, true)
  assert.equal(scoped instanceof DaemonApi, true)
  assert.equal(typeof scoped.agentSettings, 'function')
  assert.equal(typeof scoped.plugins, 'function')
  assert.equal(typeof scoped.automations, 'function')
  assert.equal(typeof scoped.call, 'function')

  await scoped.agentSettings()
  await scoped.device(null).plugins()
  await scoped.device('pc-1').automations()
  await scoped.device('pc-2').projects()

  assert.deepEqual(
    calls.map((c) => c.url),
    [
      'http://127.0.0.1:4242/devices/pc-1/agents/settings',
      'http://127.0.0.1:4242/devices/pc-1/plugins',
      'http://127.0.0.1:4242/devices/pc-1/automations',
      'http://127.0.0.1:4242/devices/pc-2/projects',
    ],
  )
})

test('MobileMachineScope forwards remote machine app sign-in, install, and capabilities', () => {
  assert.match(scopeSource, /Object\.create\(Object\.getPrototypeOf\(base\)\)/)
  assert.match(scopeSource, /\[parentApiFor,\s*targetId\]/)
  assert.match(scopeSource, /const installHarness = useCallback\(/)
  assert.match(scopeSource, /const signIn = useCallback\(/)
  assert.match(scopeSource, /const capabilitiesFor = useCallback\(/)
})

test('App.jsx keeps mobile sidebar closed on landscape rotation and closes it on Back', () => {
  assert.match(appSource, /sidebarOpen:\s*!\(isMobile \|\| narrow\)/)
  assert.match(appSource, /sidebarOpen:\s*isMobile \? false : !next/)
  assert.match(appSource, /useBack\(\(isMobile \|\| narrow\) && sidebarOpen,\s*\(\) => setSidebarOpen\(false\)\)/)
})

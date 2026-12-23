// Plugin update badges count for the computer whose Plugins page they lead
// to, and stay honest after an update, a removal or a machine switch.

import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'
import { resolveScopeMachine } from './cloud.js'
import {
  badgeCatalog, checkMachineUpdates, knownCatalog, rememberCatalog, setBadgeMachine,
} from './plugin-updates.js'
import { askForAppIcons, APP_ICON_RETRY_MS } from './harness-icons.js'
import { usableMark } from './plugins.js'

const source = (file) => readFileSync(new URL(`./${file}`, import.meta.url), 'utf8')
const catalogWith = (count) => ({
  entries: Array.from({ length: count }, () => ({ installed: {}, update: true, installable: true })),
})

test('the machine a scoped page shows is resolved one way for the page and its badges', () => {
  const machines = [{ id: 'off', online: false }, { id: 'on', online: true }]
  assert.equal(resolveScopeMachine(machines, 'local', true), 'local')
  assert.equal(resolveScopeMachine(machines, 'off', true), 'off')
  assert.equal(resolveScopeMachine(machines, 'gone', true), 'on')
  assert.equal(resolveScopeMachine([machines[0]], null, true), 'off')
  assert.equal(resolveScopeMachine([], null, true), 'local')
  assert.equal(resolveScopeMachine([], 'local', false), null)
})

test('outside a machine scope the badge counts for the computer the Plugins page shows', () => {
  const own = catalogWith(1)
  const theirs = catalogWith(2)
  rememberCatalog('pc', theirs)
  assert.equal(badgeCatalog({ catalog: own }), own)
  setBadgeMachine('pc')
  assert.equal(badgeCatalog({ catalog: own }), theirs)
  // Inside a scope the scope's own catalog is the page's.
  assert.equal(badgeCatalog({ catalog: own, scopedMachine: 'other' }), own)
  // A computer that has not answered, or is offline, counts nothing.
  setBadgeMachine('unread')
  assert.equal(badgeCatalog({ catalog: own }), undefined)
  setBadgeMachine('')
  assert.equal(badgeCatalog({ catalog: own }), undefined)
  setBadgeMachine(null)
  assert.equal(badgeCatalog({ catalog: own }), own)
})

test('the background check refreshes the computer\'s stale catalogs and reads them again', async () => {
  const calls = []
  let read = 0
  const api = {
    plugins: async () => ({ installed: [{ marketplace: 'used' }] }),
    marketplaces: async () => [{ name: 'used', enabled: true, refreshed_at: null }, { name: 'unused', enabled: true, refreshed_at: null }],
    marketplaceCatalog: async () => catalogWith(read++),
    refreshMarketplace: async (name) => { calls.push(name) },
  }
  const tried = new Map()
  await checkMachineUpdates({ api, machine: 'remote', tried })
  assert.deepEqual(calls, ['used'])
  assert.equal(knownCatalog('remote').entries.length, 1)
  await checkMachineUpdates({ api, machine: 'remote', tried })
  assert.deepEqual(calls, ['used'], 'not asked again within the retry time')
})

test('a background read does not overwrite what the page learned meanwhile', async () => {
  const newer = catalogWith(0)
  const api = {
    plugins: async () => ({ installed: [] }),
    marketplaces: async () => [],
    marketplaceCatalog: async () => { rememberCatalog('race', newer); return catalogWith(3) },
  }
  await checkMachineUpdates({ api, machine: 'race', tried: new Map() })
  assert.equal(knownCatalog('race'), newer)
})

test('the phone scope re-reads the catalog with the installed list and publishes it', () => {
  const scope = source('MobileMachineScope.jsx')
  const refresh = scope.slice(scope.indexOf('const refreshPlugins'), scope.indexOf('const refreshMarketplaces'))
  assert.match(refresh, /remoteApi\.marketplaceCatalog\(\)/)
  assert.match(refresh, /setCatalog\(/)
  assert.match(scope, /rememberCatalog\(targetId, catalog\)/)
  assert.match(scope, /scopedMachine: targetId/)
  assert.match(source('App.jsx'), /usePluginUpdateChecks\(phonePluginMachine\)/)
})

test('switching machines on the web console drops the last machine\'s plugin lists', () => {
  const web = source('web/console.jsx')
  const start = web.indexOf('// Load capabilities + projects')
  const effect = web.slice(start, web.indexOf('// ---- chat actions ----', start))
  const reset = effect.indexOf('if (pluginListsFor.current !== machineId)')
  assert.ok(reset >= 0 && reset < effect.indexOf('if (!machineId)'), 'before anything is read')
  for (const call of ['setPlugins(NO_PLUGINS)', 'setMarketplaces([])', 'setCatalog(EMPTY_CATALOG)']) {
    assert.ok(effect.includes(call), call)
  }
})

test('a computer that could not be asked for its App mark is asked again', async () => {
  const asked = new Map()
  const calls = []
  let answer = null
  const ask = async (online, now) => {
    askForAppIcons({
      wanted: [{ machine: 'b', harness: 'app' }], asked, now,
      devices: [{ id: 'b', online }],
      capabilitiesFor: async (machine) => { calls.push(machine); return answer },
    })
    await new Promise((resolve) => setImmediate(resolve))
  }
  await ask(false, 0)
  assert.equal(calls.length, 0, 'offline: not asked, and not used up')
  await ask(true, 1)
  assert.equal(calls.length, 1)
  await ask(true, 2)
  assert.equal(calls.length, 1, 'a failure waits before it is retried')
  answer = { harnesses: [] }
  await ask(true, 1 + APP_ICON_RETRY_MS)
  assert.equal(calls.length, 2)
  await ask(true, 1 + 3 * APP_ICON_RETRY_MS)
  assert.equal(calls.length, 2, 'it answered: nothing more to ask')
  await ask(false, 1 + 4 * APP_ICON_RETRY_MS)
  await ask(true, 2 + 4 * APP_ICON_RETRY_MS)
  assert.equal(calls.length, 3, 'back online: asked afresh')
})

test('two marks that both fail to decode end at the glyph', () => {
  assert.equal(usableMark(['a', 'b'], []), 'a')
  assert.equal(usableMark(['a', 'b'], ['a']), 'b')
  assert.equal(usableMark(['a', 'b'], ['a', 'b']), null)
  assert.equal(usableMark([null, 'b'], []), 'b')
  assert.match(source('PluginIcon.jsx'), /setFailedIcons\(\(failed\) => \[\.\.\.failed, catalogMark\]\)/)
})

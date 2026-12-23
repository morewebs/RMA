import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'
import {
  RETRY_MS, availableUpdates, blockedUpdateNote, marketplacesToCheck, needsNewerApp,
  unavailableNote, updateBadgeLabel, updateOffered,
} from './plugin-updates.js'
import { STALE_MS } from './plugins.js'

const source = (file) => readFileSync(new URL(`./${file}`, import.meta.url), 'utf8')
const NOW = 10 * STALE_MS
const old = NOW - STALE_MS - 1
const newer = "it needs a newer RMA: it requires 'sparkle', which this version does not have"

test('only stale, enabled marketplaces something is installed from are checked', () => {
  const marketplaces = [
    { name: 'used', enabled: true, refreshed_at: old },
    { name: 'never', enabled: true, refreshed_at: null },
    { name: 'fresh', enabled: true, refreshed_at: NOW - 1000 },
    { name: 'off', enabled: false, refreshed_at: old },
    { name: 'unused', enabled: true, refreshed_at: old },
  ]
  const installed = ['used', 'never', 'fresh', 'off', 'local'].map((marketplace) => ({ marketplace }))
  assert.deepEqual(marketplacesToCheck({ marketplaces, installed, now: NOW }), ['used', 'never'])
  assert.deepEqual(marketplacesToCheck({ marketplaces, installed: [], now: NOW }), [])
  assert.deepEqual(marketplacesToCheck({ marketplaces: null, installed: null, now: NOW }), [])
})

test('a check that did not freshen a catalog waits before it is tried again', () => {
  const marketplaces = [{ name: 'used', enabled: true, refreshed_at: old }]
  const installed = [{ marketplace: 'used' }]
  const tried = (ago) => () => NOW - ago
  assert.deepEqual(marketplacesToCheck({ marketplaces, installed, now: NOW, lastTried: tried(1000) }), [])
  assert.deepEqual(marketplacesToCheck({ marketplaces, installed, now: NOW, lastTried: tried(RETRY_MS) }), ['used'])
})

test('the count is of installed plugins with an update that can be installed', () => {
  const have = { enabled: true }
  const catalog = {
    entries: [
      { installed: have, update: true, installable: true },
      { installed: have, update: true, installable: false, why_not: newer },
      { installed: have, update: false, installable: true },
      { installed: null, update: true, installable: true },
    ],
  }
  assert.equal(availableUpdates(catalog), 1)
  assert.equal(availableUpdates(null), 0)
  assert.equal(updateOffered(catalog.entries[0]), true)
  assert.equal(updateOffered(catalog.entries[1]), false)
  assert.equal(updateOffered(undefined), false)
  assert.equal(updateBadgeLabel(1), '1 plugin update available')
  assert.equal(updateBadgeLabel(3), '3 plugin updates available')
})

test('an update that goes in by itself is not counted', () => {
  const quiet = { installed: { enabled: true }, update: true, installable: true, quiet: true }
  assert.equal(availableUpdates({ entries: [quiet, { ...quiet, quiet: false }] }), 1)
  // The entry can still be updated by hand from where it is listed.
  assert.equal(updateOffered(quiet), true)
})

test('a card says nothing about an update that waits for a newer RMA', () => {
  assert.match(source('PluginCard.jsx'), /needsNewerApp\(entry\) \? null : blockedUpdateNote\(entry\)/)
  assert.match(source('PluginsView.jsx'), /\(open \|\| !needsNewerApp\(entry\)\) && blockedUpdateNote\(entry\)/)
})

test('plugin lists are read again when the daemon changes them by itself', () => {
  assert.match(source('state/console.jsx'), /capabilities\?\.plugins_rev/)
})

test('an entry or update that needs a newer RMA says so', () => {
  const blocked = { installed: { enabled: true }, update: true, installable: false, why_not: newer }
  assert.equal(needsNewerApp(blocked), true)
  assert.equal(needsNewerApp({ installable: false, why_not: 'its source is not supported' }), false)
  assert.equal(
    blockedUpdateNote(blocked),
    `An update is available, but ${newer}. The installed copy keeps working.`,
  )
  assert.equal(
    blockedUpdateNote({ ...blocked, why_not: "its 'requires' is not a list of feature words" }),
    "An update is listed, but it cannot be installed: its 'requires' is not a list of feature words. The installed copy keeps working.",
  )
  assert.equal(blockedUpdateNote({ ...blocked, update: false }), null)
  assert.equal(blockedUpdateNote({ ...blocked, installed: null }), null)
  assert.equal(unavailableNote({ installable: false, why_not: newer }), `It needs a newer RMA: it requires 'sparkle', which this version does not have.`)
  assert.equal(unavailableNote({ installable: true }), null)
})

test('the badge is drawn on the navigation entry and both Plugins tabs, out of the layout flow', () => {
  assert.match(source('SidebarTools.jsx'), /id === 'skills' && <UpdateBadge \/>/)
  assert.match(source('SkillsPluginsPage.jsx'), /id === 'plugins' && <UpdateBadge \/>/)
  assert.match(source('PluginsView.jsx'), /t\.id === 'installed' && <UpdateBadge \/>/)
  const css = source('update-badge.css')
  assert.match(css, /\.pg-update-badge \{[\s\S]*?position: absolute;/)
  assert.match(css, /prefers-reduced-motion/)
  assert.match(css, /html\[data-reduce-motion\] \.pg-update-badge/)
  const badge = source('PluginUpdates.jsx')
  assert.match(badge, /updateBadgeLabel\(count\)/)
  assert.doesNotMatch(badge, /installStagedPlugin|stagePlugin/)
})

test('both consoles check catalogs while they are open', () => {
  assert.match(source('App.jsx'), /usePluginUpdateChecks\(phonePluginMachine\)/)
  assert.match(source('web/WebShell.jsx'), /usePluginUpdateChecks\(\)/)
})

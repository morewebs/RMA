import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'
import {
  RETRY_MS, availableUpdates, blockedUpdateNote, marketplacesToCheck, needsNewerApp,
  plainInstallError, unavailableNote, updateBadgeLabel, updateOffered,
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
  // Nothing to press either: it has no Update button anywhere.
  assert.equal(updateOffered(quiet), false)
})

test('a card says nothing about an update that waits for a newer RMA', () => {
  assert.match(source('PluginCard.jsx'), /needsNewerApp\(entry\) \? null : blockedUpdateNote\(entry\)/)
  assert.match(source('PluginsView.jsx'), /\(open \|\| !needsNewerApp\(entry\)\) && blockedUpdateNote\(entry\)/)
})

test('plugin lists are read again when the daemon changes them by itself', () => {
  assert.match(source('state/console.jsx'), /capabilities\?\.plugins_rev/)
})

test('an update for a later RMA names the version', () => {
  const why = 'it needs a newer RMA: version 0.7.0 or later, and this is 0.6.22'
  const blocked = { installed: { enabled: true }, update: true, installable: false, why_not: why }
  assert.equal(needsNewerApp(blocked), true)
  assert.equal(
    blockedUpdateNote(blocked),
    'An update is available, but it needs RMA 0.7.0 or later. The installed copy keeps working.',
  )
})

test('an entry or update that needs a newer RMA says so', () => {
  const blocked = { installed: { enabled: true }, update: true, installable: false, why_not: newer }
  assert.equal(needsNewerApp(blocked), true)
  assert.equal(needsNewerApp({ installable: false, why_not: 'its source is not supported' }), false)
  assert.equal(
    blockedUpdateNote(blocked),
    'An update is available, but it needs a newer version of RMA. The installed copy keeps working.',
  )
  assert.equal(
    blockedUpdateNote({ ...blocked, why_not: "its 'requires' is not a list of feature words" }),
    'An update is listed, but it cannot be installed: its listing has a mistake. The installed copy keeps working.',
  )
  assert.equal(blockedUpdateNote({ ...blocked, update: false }), null)
  assert.equal(blockedUpdateNote({ ...blocked, installed: null }), null)
  assert.equal(unavailableNote({ installable: false, why_not: newer }), 'It needs a newer version of RMA.')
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

test('a reason from the daemon is said without its feature words', () => {
  const why = "it needs a newer RMA: it requires 'turn_hooks', which this version does not have"
  const entry = { installed: null, installable: false, why_not: why }
  assert.equal(unavailableNote(entry), 'It needs a newer version of RMA.')
  assert.equal(
    blockedUpdateNote({ ...entry, installed: { enabled: true }, update: true }),
    'An update is available, but it needs a newer version of RMA. The installed copy keeps working.',
  )
  assert.equal(
    plainInstallError(`openremote.json: ${why}`),
    'This plugin needs a newer version of RMA. Update RMA, then try again.',
  )
  assert.equal(plainInstallError('the folder is in use'), 'the folder is in use')
  assert.equal(plainInstallError('The daemon refused this: \u201cgit clone failed\u201d.'), 'RMA could not do this: \u201cgit clone failed\u201d.')
  assert.equal(
    unavailableNote({ why_not: "its 'requires' is not a list of feature words" }),
    'Its listing has a mistake.',
  )
  assert.match(source('InstallPluginModal.jsx'), /setError\(plainInstallError\(errorCopy\(err\)\)\)/)
  // A refused removal reads the same way.
  assert.match(source('PluginsView.jsx'), /setError\(plainInstallError\(errorCopy\(err\)\)\)/)
  assert.match(source('PluginCard.jsx'), /title=\{unavailableNote\(entry\) \?\? undefined\}/)
})

test('an update keeps the plugin where it is, with no choice to make again', () => {
  const modal = source('InstallPluginModal.jsx')
  assert.match(modal, /const updatingEntry = Boolean\(entry\?\.installed\)/)
  assert.match(modal, /`\$\{updatingEntry \? 'Update' : 'Install'\} \$\{name \?\? 'the plugin'\}`/)
  assert.match(modal, /keepsPlace=\{keepsPlace\}/)
  assert.match(source('PluginInstallReview.jsx'), /\{!keepsPlace && \(\s*<InstallScope/)
})

test('an open detail follows the plugin as it changes underneath', () => {
  assert.match(source('PluginDiscover.jsx'), /all\.find\(\(e\) => e\.id === inspectedEntry\.id\)/)
})

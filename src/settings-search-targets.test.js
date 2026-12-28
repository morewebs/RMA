// Every row the settings search can produce must be a row the view can point at.
//
// The search answers with a key, the view highlights `[data-stg="<key>"]`, and a
// key with no attribute behind it opens the right tab and marks nothing, which
// reads as a search that found something it cannot show. Two such keys shipped
// that way (an endpoint's add control, and the archived rows' Restore and
// Delete), so this pins the pair rather than each attribute by hand.
//
// Source text, because the console suite has no renderer. The keys the search
// builds interpolate an id (`endpoint-${h.id}-${entry.id}`), so both sides are
// compared with every `${...}` collapsed to one placeholder: what this proves is
// that a marking site exists for each shape of key, not that it lands on the row
// the person meant.
//
// A feature folder's tabs (src/features/<id>/settings.js) are read from the
// registry: every row it adds must be marked in one of that folder's own .jsx
// files, since no shared file draws it.

import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync, readdirSync } from 'node:fs'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { FEATURES_DIR, readFeatureFolders } from './features/manifests.node.js'
import { buildSettingsRegistry } from './features/settings-registry.js'
import { OWN_SETTINGS } from './settings-search.js'

const read = (name) => readFileSync(new URL(`./${name}`, import.meta.url), 'utf8')

// The files that can carry a marking attribute: a key produced for one of these
// views has to be marked somewhere among them.
const PAGES = readdirSync(new URL('./settings-pages/', import.meta.url)).map((name) => `settings-pages/${name}`)
const VIEWS = [...PAGES, 'SettingsModelsSection.jsx', 'McpServersSection.jsx', 'PluginsView.jsx', 'PluginSettings.jsx', 'UpdatesRow.jsx', 'IntegrationModeSection.jsx', 'WeekReview.jsx', 'HarnessManagerModal.jsx', 'AppSettingRows.jsx', 'models/ModelsManager.jsx']

const shape = (key) => key.replace(/\$\{[^}]+\}/g, '*')
const MARK = /data-stg=(?:"([^"]+)"|\{(?:app \? )?`([^`]+)`(?: : undefined)?\}|'([^']+)')/g
const marks = (text) => [...text.matchAll(MARK)].map((m) => m[1] ?? m[2] ?? m[3])

// The row keys among `keys` that no text in `sources` marks.
const unmarked = (keys, sources) => {
  const markedShapes = new Set(sources.flatMap(marks).map(shape))
  return keys.filter((k) => !markedShapes.has(shape(k)))
}

test('every key the settings search can produce has a data-stg target', () => {
  const search = read('settings-search.js')
  const keys = new Set()
  for (const m of search.matchAll(/key:\s*(?:'([^']+)'|`([^`]+)`)/g)) keys.add(m[1] ?? m[2])
  assert.ok(keys.size >= 8, `the search produces its keys here (found ${keys.size})`)

  const orphans = unmarked([...keys], VIEWS.map(read))
  assert.deepEqual(orphans, [], `these search keys point at nothing: ${orphans.join(', ')}`)
})

// Every row each feature folder under `dir` adds, with the keys its own .jsx
// files leave unmarked.
async function featureRows(dir) {
  const built = buildSettingsRegistry(await readFeatureFolders(dir), OWN_SETTINGS)
  assert.deepEqual(built.problems, [], built.problems.join('\n'))
  return built.features.map(({ folder, rows }) => {
    const files = readdirSync(join(dir, folder)).filter((name) => name.endsWith('.jsx'))
    const sources = files.map((name) => readFileSync(join(dir, folder, name), 'utf8'))
    return { folder, rows: rows.length, orphans: unmarked(rows.map((r) => r.key), sources) }
  })
}

test('every row a feature folder adds has a data-stg target in that folder', async () => {
  for (const { folder, orphans } of await featureRows(FEATURES_DIR)) {
    assert.deepEqual(orphans, [], `src/features/${folder}: these search keys point at nothing: ${orphans.join(', ')}`)
  }
  // The same sweep over the test-only folder, so it is never vacuous.
  const fixtures = await featureRows(fileURLToPath(new URL('../scripts/fixtures/feature-settings/', import.meta.url)))
  assert.deepEqual(fixtures.map(({ folder, rows }) => [folder, rows]), [['sample', 2], ['sample-group', 1]])
  assert.deepEqual(fixtures.flatMap(({ orphans }) => orphans), [])
})

test('the feature sweep catches a row with no target', () => {
  const marked = '<div className="pn-row" data-stg="pulse-volume" />'
  assert.deepEqual(unmarked(['pulse-volume', 'pulse-quiet'], [marked]), ['pulse-quiet'])
  assert.deepEqual(unmarked(['pulse-volume'], []), ['pulse-volume'], 'a folder with no .jsx marks nothing')
})

test('the key the view highlights is the key the search answered with', () => {
  // The view looks the answer up by attribute, so the selector has to be the
  // plain key: a prefixed or case-folded selector would miss every dynamic key.
  const view = read('SettingsView.jsx')
  assert.match(view, /querySelector\(`\[data-stg="\$\{CSS\.escape\(flash\)\}"\]`\)/)
})

test('contextual sections and plugin links target the settings popup people actually see', () => {
  const app = read('App.jsx')
  const popup = app.slice(app.indexOf("{popup === 'settings' ? ("))
  assert.match(app, /showPopup = useCallback\(\(asked, said\) => \{\s*const \{ name, options \} = popupFor\(asked, said\)/)
  assert.match(app, /showPopup\('settings', section \? \{ section \} : \{ section: 'plugins', key: settingsKey\(pluginId\) \}\)/)
  assert.match(popup, /<SettingsView[\s\S]*?target=\{settingsTarget\}/)
})

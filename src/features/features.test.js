// Every folder under src/features/ is a feature view, settings for Settings
// (settings.js, see settings-wiring.test.js), or both. Each view must hold a
// manifest that passes the registry's checks, a View.jsx to draw, and a glyph
// Phosphor really has. The registry's own lists are pinned against the
// console's: the ids it refuses, the sidebar groups it knows.

import assert from 'node:assert/strict'
import test from 'node:test'
import { existsSync, readFileSync, readdirSync, statSync } from 'node:fs'
import { FEATURES_DIR, readFeatureFolders } from './manifests.node.js'
import { RESERVED_VIEW_IDS, SIDEBAR_GROUPS, buildFeatureRegistry, isSettingsOnly } from './registry.js'
import { FEATURES } from './views.js'
import { SHORTCUTS, SIDEBAR_TOOL_GROUPS } from '../sidebar-tools.js'
import { POPUP_VIEWS } from '../popups.js'
import { searchViewRows } from '../app-search.js'
import { consoleSources } from '../console-sources.js'

const src = new URL('../', import.meta.url)
const read = (path) => readFileSync(new URL(path, src), 'utf8')
const glyph = (name) => existsSync(new URL(`../../node_modules/@phosphor-icons/react/dist/csr/${name}.es.js`, import.meta.url))
const quoted = (text) => [...text.matchAll(/'([^']+)'/g)].map((m) => m[1])

test('every folder under src/features with a view has a valid manifest and a view', async () => {
  const folders = readdirSync(FEATURES_DIR).filter((name) => statSync(new URL(name, new URL('./', import.meta.url))).isDirectory())
  const entries = await readFeatureFolders()
  assert.deepEqual(entries.map((e) => e.folder), folders.sort())
  const registry = buildFeatureRegistry(entries)
  assert.deepEqual(registry.problems, [], registry.problems.join('\n'))
  assert.deepEqual(registry.ids, entries.filter((e) => !isSettingsOnly(e)).map((e) => e.folder))
  // The lists the console was built from are the same ones.
  assert.deepEqual(FEATURES.ids, registry.ids)
  assert.deepEqual(FEATURES.problems, [])
})

test("every feature's icon is a real Phosphor glyph", () => {
  assert.ok(glyph('Cube'), 'the check itself can see the glyph files')
  const missing = FEATURES.features.filter((f) => !glyph(f.icon)).map((f) => `${f.id}: ${f.icon}`)
  assert.deepEqual(missing, [], `@phosphor-icons/react has no ${missing.join(', ')}`)
})

test("the ids a feature may not take cover every one of the console's own views", () => {
  const app = read('App.jsx')
  const web = read('web/WebShell.jsx')
  const builtIn = new Set([
    ...quoted(app.match(/const STATIC_VIEWS = \[([^\]]+)\]/)[1]),
    ...quoted(app.match(/const BOT_SURFACE_VIEWS = \[([^\]]+)\]/)[1]),
    ...quoted(web.match(/const STATIC_VIEWS = \[([^\]]+)\]/)[1]),
    ...Object.keys(SHORTCUTS).filter((id) => !FEATURES.byId.has(id)),
    ...POPUP_VIEWS.filter((id) => !FEATURES.byId.has(id)),
  ])
  assert.ok(builtIn.size >= 16, `read ${builtIn.size} built-in ids`)
  const open = [...builtIn].filter((id) => !RESERVED_VIEW_IDS.has(id))
  assert.deepEqual(open, [], `a feature could take these: ${open.join(', ')}`)
})

test('the sidebar groups a manifest may name are the sidebar groups', () => {
  assert.deepEqual(SIDEBAR_TOOL_GROUPS.map((g) => g.label), SIDEBAR_GROUPS)
})

test("no feature repeats a built-in view's name", () => {
  const builtInNames = new Set(searchViewRows([...RESERVED_VIEW_IDS]).map((row) => row.name))
  const clashes = FEATURES.features.filter((f) => builtInNames.has(f.label)).map((f) => f.label)
  assert.deepEqual(clashes, [])
})

test('no file under src/features has an em dash', () => {
  const files = consoleSources((path) => path.startsWith('features/'))
  assert.ok(files.includes('features/registry.js'))
  for (const path of files) assert.doesNotMatch(read(path), /\u2014/, path)
})

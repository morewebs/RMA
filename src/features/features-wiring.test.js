// The console reads the feature views registry instead of naming views one
// by one. The plain modules are proved live: a child Node process points the
// manifest loader at the test-only folder scripts/fixtures/feature-views/
// (RMA_FEATURES_DIR) and reads the lists the console is built from. The
// shells, the sidebar and the palette are React with no DOM here, so their
// wiring is read from source, as board-wiring.test.js does.

import assert from 'node:assert/strict'
import test from 'node:test'
import { execFileSync } from 'node:child_process'
import { readFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { readFeatureFolders } from './manifests.node.js'
import { buildFeatureRegistry } from './registry.js'

const repo = new URL('../../', import.meta.url)
const read = (path) => readFileSync(new URL(path, repo), 'utf8')
const fixtures = fileURLToPath(new URL('scripts/fixtures/feature-views/', repo))

// What the console's plain modules hold when the fixture folder is the one
// this build carries.
const probe = `
  const load = (path) => import(new URL(path, process.env.SRC_URL))
  const { ACTIONS, effectiveBindings } = await load('shortcuts.js')
  const { SHORTCUTS, SIDEBAR_TOOL_GROUPS, DEFAULT_SHORTCUTS, sidebarShortcuts, shortcutShown } = await load('sidebar-tools.js')
  const { POPUP_VIEWS } = await load('popups.js')
  const { DIRECT_HIDDEN_SIDEBAR_TOOLS, visibleToolsForMode } = await load('integration-mode.js')
  const { searchViewRows } = await load('app-search.js')
  const { PLUGIN_KEY_ACTIONS } = await load('plugin-runtime.js')
  const { FEATURES } = await load('features/views.js')
  console.log(JSON.stringify({
    ids: FEATURES.ids,
    problems: FEATURES.problems,
    actions: ACTIONS.filter((a) => a.id.startsWith('view-sample')),
    bindings: { sample: effectiveBindings({})['view-sample'], popup: effectiveBindings({})['view-sample-popup'] },
    shortcuts: SHORTCUTS,
    defaults: DEFAULT_SHORTCUTS,
    kept: sidebarShortcuts(['board', 'sample', 'sample-popup']),
    shownOnWeb: ['sample', 'sample-popup', 'board'].filter((id) => shortcutShown(id, { web: true })),
    groups: SIDEBAR_TOOL_GROUPS.map((g) => [g.label, g.items.map((i) => i.id)]),
    popups: POPUP_VIEWS,
    hidden: [...DIRECT_HIDDEN_SIDEBAR_TOOLS],
    direct: visibleToolsForMode(['board', 'sample', 'machines'], { integration_level: 'direct' }),
    rows: searchViewRows(['board', 'sample', 'sample-popup']).map((r) => [r.key, r.name, r.terms ?? null]),
    pass: ['view-sample', 'view-sample-popup'].filter((id) => PLUGIN_KEY_ACTIONS.has(id)),
  }))
`

test('the test-only fixture folder is two valid feature views', async () => {
  const registry = buildFeatureRegistry(await readFeatureFolders(fixtures))
  assert.deepEqual(registry.problems, [])
  assert.deepEqual(registry.ids, ['sample', 'sample-popup'])
})

test("the console's plain modules pick up a feature folder", () => {
  const out = execFileSync(process.execPath, ['--input-type=module', '-e', probe], {
    env: { ...process.env, RMA_FEATURES_DIR: fixtures, SRC_URL: new URL('src/', repo).href },
    encoding: 'utf8',
  })
  const seen = JSON.parse(out.trim().split('\n').at(-1))
  assert.deepEqual(seen.ids, ['sample', 'sample-popup'])
  assert.deepEqual(seen.problems, [])
  // The keyboard catalog: one navigation action each, with the default key
  // live and the other bindable.
  assert.deepEqual(seen.actions, [
    { id: 'view-sample', group: 'navigation', label: 'Sample', keys: 'Mod+Alt+Shift+Y', navigates: true },
    { id: 'view-sample-popup', group: 'navigation', label: 'Sample window', keys: null, navigates: true },
  ])
  assert.deepEqual(seen.bindings, { sample: 'Mod+Alt+Shift+Y', popup: null })
  assert.deepEqual(seen.pass, ['view-sample', 'view-sample-popup'])
  // The sidebar: offered as a tile, never switched on by itself, kept in the
  // stored list, hidden on the web only when the manifest says so.
  assert.equal(seen.shortcuts.sample, 'Sample')
  assert.equal(Object.hasOwn(seen.shortcuts, 'sample-popup'), false)
  assert.deepEqual(seen.defaults, ['bots', 'board', 'automations', 'skills', 'machines'])
  assert.deepEqual(seen.kept, ['board', 'sample'])
  assert.deepEqual(seen.shownOnWeb, ['sample', 'board'])
  assert.deepEqual(seen.groups, [['Work', ['board', 'issues', 'sample']], ['Setup', ['automations', 'skills', 'plugins']]])
  // Over the app, and off in Direct mode.
  assert.deepEqual(seen.popups, ['settings', 'metrics', 'mobile', 'sample-popup'])
  assert.deepEqual(seen.hidden, ['bots', 'board', 'automations', 'skills', 'sample'])
  assert.deepEqual(seen.direct, ['machines'])
  // Search: the label and the manifest's terms.
  assert.deepEqual(seen.rows, [
    ['view:board', 'Board', ['kanban', 'tasks', 'backlog']],
    ['view:sample', 'Sample', ['fixture', 'example']],
    ['view:sample-popup', 'Sample window', []],
  ])
})

test('App.jsx routes, draws and wires the feature views', () => {
  const app = read('src/App.jsx')
  assert.match(app, /import \{ FEATURES, FeatureShortcuts, FeatureView, featureById, isFeatureView \} from '\.\/features\/index\.jsx'/)
  assert.match(app, /const STATIC_VIEWS = \[[^\]]*\.\.\.BOT_SURFACE_VIEWS, \.\.\.FEATURES\.ids\]/)
  assert.match(app, /isPluginView\(view\) \? \([\s\S]*?\) : isFeatureView\(view\) \? \(\s*featureContent\(view\)\s*\) : view === 'teams'/)
  assert.match(app, /view === 'settings' \|\| view === 'account' \? \(/)
  assert.match(app, /<FeatureView id=\{id\} web=\{false\} paired=\{false\} popup=\{inPopup\}/)
  assert.match(app, /isMobile && scope \? \(\s*<MobileMachineScope [^>]*allowLocal=\{scope === 'allow-local'\} hideBar=\{NAMES_ITS_MACHINE\.has\(id\)\}>/)
  assert.match(app, /isFeatureView\(popup\) \? \(\s*<ComponentBoundary label=\{featureById\(popup\)\.label\}>\{featureContent\(popup, true\)\}<\/ComponentBoundary>/)
  assert.match(app, /\}\[popup\] \?\? featureById\(popup\)\?\.label\}/)
  assert.match(app, /if \(isFeatureView\(v\)\) return featureById\(v\)\.label/)
  assert.match(app, /<FeatureShortcuts onOpen=\{goView\} enabled=\{activeKeys\} \/>/)
})

test('the web console routes, draws and wires the feature views it carries', () => {
  const web = read('src/web/WebShell.jsx')
  assert.match(web, /'teams',\s*\n\s*\/\/[^\n]*\n\s*\.\.\.FEATURES\.webIds,\s*\n\]/)
  assert.match(web, /const PAIRED_STATIC = new Set\(\[[^\]]*\.\.\.FEATURES\.pairedIds\]\)/)
  assert.match(web, /const WEB_POPUPS = new Set\(\['settings', 'metrics', \.\.\.FEATURES\.popupIds\.filter\(\(id\) => STATIC\.has\(id\)\)\]\)/)
  assert.equal((web.match(/WEB_POPUPS\.has\(/g) ?? []).length, 4, 'showPopup, an address, goView and select all ask WEB_POPUPS')
  assert.match(web, /if \(isFeatureView\(view\)\) return featureContent\(view\)\s*\n\s*return null/)
  assert.match(web, /<FeatureView id=\{id\} web paired=\{paired\} popup=\{inPopup\}/)
  assert.match(web, /paired \? \['new', 'machines', 'account', 'settings', \.\.\.FEATURES\.pairedIds\] : STATIC_VIEWS/)
  assert.match(web, /<FeatureShortcuts onOpen=\{goView\} enabled=\{full\} web \/>/)
})

test('the sidebar, its settings and the palette read the registry', () => {
  const tools = read('src/SidebarTools.jsx')
  assert.match(tools, /import \{ FEATURE_ICONS \} from '\.\/features\/index\.jsx'/)
  assert.match(tools, /\.\.\.FEATURE_ICONS,\s*\n\}/)
  assert.match(tools, /shortcutShown\(id, \{ web \}\)/)
  assert.match(read('src/Sidebar.jsx'), /<SidebarTools [^>]*paired=\{paired\} web=\{web\}>/)
  assert.match(read('src/SidebarShortcutsSetting.jsx'), /shortcutShown\(id, \{ web \}\)/)
  assert.match(read('src/settings-pages/Sidebar.jsx'), /<SidebarShortcutsSetting tools=\{prefs\.sidebar_tools\} web=\{web\}/)
  const palette = read('src/CommandPalette.jsx')
  assert.match(palette, /const viewGlyph = \{[^}]*\.\.\.FEATURE_ICONS,\s*\n\}/)
})

test('the registry module loads views lazily and wires each shortcut', () => {
  const index = read('src/features/index.jsx')
  assert.match(index, /import \* as GLYPHS from 'virtual:feature-icons'/)
  assert.match(index, /import\.meta\.glob\('\.\/\*\/View\.jsx'\)/)
  assert.match(index, /lazy\(loaders\[/)
  assert.match(index, /useShortcut\(`view-\$\{id\}`, \(\) => onOpen\(id\), enabled\)/)
  assert.match(read('src/features/manifests.vite.js'), /import\.meta\.glob\('\.\/\*\/manifest\.js', \{ eager: true, import: 'default' \}\)/)
  const pkg = JSON.parse(read('package.json'))
  assert.deepEqual(pkg.imports['#feature-manifests'], {
    browser: './src/features/manifests.vite.js',
    default: './src/features/manifests.node.js',
  })
  for (const config of ['vite.config.js', 'vite.web.config.js']) {
    const text = read(config)
    assert.match(text, /import \{ featureViews \} from '\.\/vite\.features\.js'/, config)
    assert.match(text, /plugins: \[workspaceBoot\(\), featureViews\(\), react\(\)/, config)
  }
})

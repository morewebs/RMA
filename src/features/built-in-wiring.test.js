// What a built-in plugin's switch takes with it. The plain modules are proved
// live: a child Node process points the folder loader at the test-only folder
// scripts/fixtures/built-in-plugins/ and moves the switch. The components are
// React with no DOM here, so their wiring is read from source.

import assert from 'node:assert/strict'
import test from 'node:test'
import { execFileSync } from 'node:child_process'
import { readFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'

const repo = new URL('../../', import.meta.url)
const read = (path) => readFileSync(new URL(path, repo), 'utf8')

const probe = `
  const kept = new Map()
  globalThis.window = {
    location: { search: '' }, addEventListener() {},
    localStorage: { getItem: (key) => kept.get(key) ?? null, setItem: (key, value) => kept.set(key, value) },
  }
  const load = (path) => import(new URL(path, process.env.SRC_URL))
  const { BUILT_IN, builtInStore } = await load('features/built-in.js')
  const { shortcutShown } = await load('sidebar-tools.js')
  const { shownActions } = await load('shortcuts.js')
  const { searchSettingRows, searchViewRows } = await load('app-search.js')
  const s = await load('settings-search.js')
  const seen = () => ({
    tile: shortcutShown('sample'),
    key: shownActions(true).some(({ id }) => id === 'view-sample'),
    view: searchViewRows(['board', 'sample']).map(({ key }) => key),
    tab: s.visibleSections(false).some(({ id }) => id === 'sample'),
    phoneTab: s.visibleSections(true).some(({ id }) => id === 'sample'),
    grouped: s.visibleSettingGroups(false).some(({ sections }) => sections.some(({ id }) => id === 'sample')),
    rows: searchSettingRows({ browser: true }).filter(({ key }) => /sample/.test(key)).map(({ key }) => key).sort(),
  })
  const before = seen()
  const kept1 = builtInStore.set('sample', false)
  const off = seen()
  builtInStore.set('sample', true)
  console.log(JSON.stringify({ problems: BUILT_IN.problems, kept1, before, off, after: seen() }))
`

test('off takes the view, tile, key, tab and search rows; on brings them back', () => {
  const out = execFileSync(process.execPath, ['--input-type=module', '-e', probe], {
    env: { ...process.env, RMA_FEATURES_DIR: fileURLToPath(new URL('scripts/fixtures/built-in-plugins/', repo)), SRC_URL: new URL('src/', repo).href },
    encoding: 'utf8',
  })
  const s = JSON.parse(out.trim().split('\n').at(-1))
  assert.deepEqual(s.problems, [])
  assert.equal(s.kept1, true)
  assert.deepEqual(s.before, {
    tile: true, key: true, view: ['view:board', 'view:sample'], tab: true, phoneTab: true, grouped: true,
    rows: ['setting:keyboard-view-sample', 'setting:sample', 'setting:sample-volume'],
  })
  assert.deepEqual(s.off, { tile: false, key: false, view: ['view:board'], tab: false, phoneTab: false, grouped: false, rows: [] })
  assert.deepEqual(s.after, s.before)
})

test('Installed lists them with a switch, a Built in mark and no Remove', () => {
  const view = read('src/PluginsView.jsx')
  assert.match(view, /const installed = \[\.\.\.\(elsewhere \? \[\] : pluginHost\?\.builtIns \?\? \[\]\), \.\.\.added\]/)
  assert.match(view, /<BuiltInPluginRow/)
  const row = read('src/BuiltInPluginRow.jsx')
  assert.match(row, />Built in</)
  assert.doesNotMatch(row, /removePlugin|>\s*Remove\s*</)
  // What turning it off ends is asked before anything ends.
  assert.match(row, /const ends = enabled \? await builtInEnding\(id\) : null\s+if \(ends\) setEnding\(ends\)\s+else await setBuiltIn\(id, !enabled\)/)
})

test('off is kept only after what ran has ended, and the background goes with the switch', () => {
  const host = read('src/features/built-in-host.jsx')
  assert.match(host, /if \(!on\) await partsOf\(id\)\.off\?\.\(\)\s+if \(!builtInStore\.set\(id, on\)\) throw/)
  assert.match(host, /HERE\.filter\(\(\{ id \}\) => switches\[id\] && partsOf\(id\)\.Background\)/)
  assert.match(read('src/plugins-host.jsx'), /\{!outer && <BuiltInBackgrounds \/>\}/)
  assert.match(read('src/features/index.jsx'), /switches\[f\.id\] !== false/)
})

test('Settings, Notifications and Sounds follow the switch', () => {
  assert.match(read('src/SettingsView.jsx'), /visibleSettingGroups\(isMobile, \{ web \}\), \[web, builtIns\]\)/)
  assert.match(read('src/features/notify/Settings.jsx'), /kindShown\(kind\.id\)/)
  assert.match(read('src/features/sounds/Settings.jsx'), /cueShown\(cue\.name\)/)
})

test('a running Focus timer shows in the title bar, and only while it runs and is on', () => {
  assert.match(read('src/features/built-in-host.jsx'), /enabled && partsOf\(id\)\.Indicator/)
  assert.match(read('src/TitleBar.jsx'), /<div className="tb-right">\s*<BuiltInIndicators \/>/)
  assert.match(read('src/features/focus/Indicator.jsx'), /if \(!state\?\.phase\) return null/)
  assert.match(read('src/features/focus/Plugin.jsx'), /export default \{ Background, Indicator, ending, off \}/)
})

test('the Focus timer says what off ends, and asks the shell to end it', () => {
  const focus = read('src/features/focus/Plugin.jsx')
  assert.match(focus, /if \(!state\?\.phase\) return null/)
  assert.match(focus, /focusCommands\.set\(\{ \.\.\.state, enabled: false \}\)/)
  assert.match(focus, /return watchFocus\(/)
  assert.doesNotMatch(read('src/features/notify/NotifyWatcher.jsx'), /watchFocus|phaseNews/)
})

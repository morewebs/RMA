// Settings reads the feature settings registry instead of naming every tab.
// The plain modules are proved live: a child Node process points the folder
// loader at the test-only folder scripts/fixtures/feature-settings/
// (RMA_FEATURES_DIR) and reads the lists Settings and both searches are built
// from. SettingsView is React with no DOM here, so its wiring is read from
// source. The real src/features/ is held to the same checks.

import assert from 'node:assert/strict'
import test from 'node:test'
import { execFileSync } from 'node:child_process'
import { existsSync, readFileSync, readdirSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { readFeatureFolders } from './manifests.node.js'
import { buildFeatureRegistry } from './registry.js'
import { buildSettingsRegistry } from './settings-registry.js'
import { FEATURE_SETTINGS, OWN_SETTINGS, SECTIONS, SETTING_GROUPS } from '../settings-search.js'

const repo = new URL('../../', import.meta.url)
const read = (path) => readFileSync(new URL(path, repo), 'utf8')
const fixtures = fileURLToPath(new URL('scripts/fixtures/feature-settings/', repo))
const glyph = (name) => existsSync(new URL(`node_modules/@phosphor-icons/react/dist/csr/${name}.es.js`, repo))

const probe = `
  const load = (path) => import(new URL(path, process.env.SRC_URL))
  const s = await load('settings-search.js')
  const { searchSettingRows } = await load('app-search.js')
  const { FEATURES } = await load('features/views.js')
  const ids = (list) => list.map((x) => x.id)
  console.log(JSON.stringify({
    problems: s.FEATURE_SETTINGS.problems,
    groups: ids(s.SETTING_GROUPS),
    group: s.SETTING_GROUPS.find((g) => g.id === 'sample-group'),
    sections: ids(s.SECTIONS),
    sample: s.SECTIONS.find((x) => x.id === 'sample'),
    desktop: s.visibleSettingGroups(false).map((g) => [g.id, ids(g.sections)]),
    phone: ids(s.visibleSections(true)),
    web: ids(s.visibleSections(false, { web: true })),
    entries: s.SETTINGS_ENTRIES.filter((e) => e.section.startsWith('sample')),
    found: s.searchSettings('chime').slice(0, 1).map((e) => e.key),
    foundRow: s.searchSettings('quiet hours').slice(0, 1).map((e) => e.key),
    location: s.settingLocation('sample-group-more'),
    appSearch: searchSettingRows({}).filter((r) => r.key.startsWith('setting:sample')).map((r) => [r.key, r.sub]),
    appSearchPhone: searchSettingRows({ mobile: true }).filter((r) => r.key.startsWith('setting:sample')).map((r) => r.key),
    views: FEATURES.ids,
    viewProblems: FEATURES.problems,
    icons: s.FEATURE_SETTINGS.icons,
    owners: [...s.FEATURE_SETTINGS.owners],
  }))
`

const seen = () => {
  const out = execFileSync(process.execPath, ['--input-type=module', '-e', probe], {
    env: { ...process.env, RMA_FEATURES_DIR: fixtures, SRC_URL: new URL('src/', repo).href },
    encoding: 'utf8',
  })
  return JSON.parse(out.trim().split('\n').at(-1))
}

test('the test-only fixture folder is valid feature settings', async () => {
  const entries = await readFeatureFolders(fixtures)
  assert.deepEqual(buildSettingsRegistry(entries, OWN_SETTINGS).problems, [])
  // A folder with settings only is not a view; one with both is both.
  assert.deepEqual(buildFeatureRegistry(entries).ids, ['sample-group'])
  assert.deepEqual(buildFeatureRegistry(entries).problems, [])
})

test("Settings and both searches pick up a feature's groups, tabs and rows", () => {
  const s = seen()
  assert.deepEqual(s.problems, [])
  assert.deepEqual(s.viewProblems, [])
  assert.deepEqual(s.views, ['sample-group'])
  // The new group sits before Browser, with its own words and no glyph.
  assert.deepEqual(s.groups, ['account', 'preferences', 'sidebar', 'startup', 'notifications', 'island', 'focus', 'keyboard', 'projects', 'integrations', 'agents', 'models', 'mcp-servers', 'plugins', 'sample-group', 'browser', 'machine-mcp', 'connected-apps', 'support'])
  assert.deepEqual(s.group, { id: 'sample-group', label: 'Sample group', detail: 'A group a feature adds' })
  assert.deepEqual(s.icons, { 'sample-group': 'Bell' })
  // A tab in an existing group follows that group's own tabs.
  assert.deepEqual(s.desktop.find(([id]) => id === 'preferences')[1], ['appearance', 'sample'])
  assert.deepEqual(s.desktop.find(([id]) => id === 'sample-group')[1], ['sample-group', 'sample-group-more'])
  assert.deepEqual(s.sections, s.desktop.flatMap(([, ids]) => ids), 'SECTIONS is in rail order')
  assert.deepEqual(s.sample, { id: 'sample', label: 'Sample cues', group: 'preferences', phone: true, web: true, machine: true, last: false })
  // A phone drops the phone:false tabs, the web console the web:false one.
  assert.ok(s.phone.includes('sample') && !s.phone.includes('sample-group') && !s.phone.includes('sample-group-more'))
  assert.ok(s.web.includes('sample') && s.web.includes('sample-group-more') && !s.web.includes('sample-group'))
  // The index carries each tab (with its blurb and terms) and each row.
  const tab = s.entries.find((e) => e.key === 'sample')
  assert.equal(tab.detail, 'What the sample feature plays.')
  assert.ok(tab.terms.includes('chime') && tab.terms.includes('Appearance'))
  assert.deepEqual(s.entries.filter((e) => e.key !== e.section).map((e) => e.key), ['sample-volume', 'sample-quiet', 'sample-group-switch'])
  assert.deepEqual(s.found, ['sample'])
  assert.deepEqual(s.foundRow, ['sample-quiet'])
  assert.equal(s.location, 'Sample group / More samples')
  // The app-wide search lists them where they show.
  assert.ok(s.appSearch.some(([key, sub]) => key === 'setting:sample-volume' && sub === 'Appearance / Sample cues'))
  assert.ok(s.appSearchPhone.includes('setting:sample-quiet'))
  assert.ok(!s.appSearchPhone.includes('setting:sample-group-switch'))
  assert.deepEqual(s.owners, [['sample', 'sample'], ['sample-group', 'sample-group'], ['sample-group-more', 'sample-group']])
})

test('with no feature settings the lists are the console\'s own', () => {
  if (FEATURE_SETTINGS.sections.length) return
  assert.deepEqual(SETTING_GROUPS.map((g) => g.id), OWN_SETTINGS.groups.map((g) => g.id))
  assert.deepEqual(SECTIONS, OWN_SETTINGS.sections)
})

test('every settings.js under src/features passes, and its group glyphs are real', async () => {
  const entries = await readFeatureFolders()
  const built = buildSettingsRegistry(entries, OWN_SETTINGS)
  assert.deepEqual(built.problems, [], built.problems.join('\n'))
  assert.deepEqual(FEATURE_SETTINGS.problems, [])
  assert.deepEqual(FEATURE_SETTINGS.sections.map((s) => s.id), built.sections.map((s) => s.id))
  assert.ok(glyph('Bell'), 'the check itself can see the glyph files')
  const missing = Object.entries(built.icons).filter(([, name]) => !glyph(name)).map(([id, name]) => `${id}: ${name}`)
  assert.deepEqual(missing, [], `@phosphor-icons/react has no ${missing.join(', ')}`)
})

// Settings.jsx is React, so Node cannot load it: its default export is read
// as source. Each tab's id must be a key there, quoted or bare.
const drawnTabs = (source) => {
  const body = source.slice(source.search(/export default \{/))
  return (id) => new RegExp(`(?:^|[\\s{,])(?:'${id}'|"${id}"|${/^[a-z][a-z0-9]*$/.test(id) ? id : '(?!)'})\\s*:`, 'm').test(body)
}

test("each Settings.jsx draws every one of its folder's tabs", async () => {
  for (const [dir, base] of [[undefined, 'src/features'], [fixtures, 'scripts/fixtures/feature-settings']]) {
    const built = buildSettingsRegistry(await readFeatureFolders(dir), OWN_SETTINGS)
    for (const feature of built.features) {
      const source = read(`${base}/${feature.folder}/Settings.jsx`)
      assert.match(source, /export default \{/, `${feature.folder}/Settings.jsx: a default export of section id to component`)
      const draws = drawnTabs(source)
      const undrawn = feature.sections.filter((s) => !draws(s.id)).map((s) => s.id)
      assert.deepEqual(undrawn, [], `${feature.folder}/Settings.jsx draws nothing for ${undrawn.join(', ')}`)
    }
  }
  // The reader itself: a missing key is caught.
  assert.equal(drawnTabs("export default { 'sample-x': A }")('sample-y'), false)
  assert.equal(drawnTabs('export default {\n  sample: A,\n}')('sample'), true)
})

test('SettingsView draws each feature tab in the shared wrapper', () => {
  const view = read('src/SettingsView.jsx')
  const pages = [
    view,
    read('src/SettingsModelsSection.jsx'),
    ...readdirSync(new URL('src/settings-pages/', repo)).map((name) => read(`src/settings-pages/${name}`)),
  ].join('\n')
  assert.match(view, /import \{ FeatureSettingsSection \} from '\.\/features\/settings-sections\.jsx'/)
  assert.match(read('src/settings-icons.js'), /const CATEGORY_ICONS = \{[^}]*\.\.\.FEATURE_CATEGORY_ICONS,\s*\}/)
  const block = view.slice(view.indexOf('sections.filter((s) => FEATURE_SETTINGS.owners.has(s.id)).map((s) => ('))
  assert.ok(block.length < view.length, 'the feature tabs are mapped, and only the ones this console shows')
  assert.match(view, /const sections = useMemo\(\(\) => categories\.flatMap\(\(category\) => category\.sections\), \[categories\]\)/)
  const feature = block.slice(0, block.indexOf('</Page>'))
  assert.match(feature, /<Page key=\{s\.id\} id=\{s\.id\} title=\{s\.label\} lead=\{FEATURE_SETTINGS\.blurbs\[s\.id\]\}>/)
  assert.match(feature, /<FeatureSettingsSection id=\{s\.id\} label=\{s\.label\} web=\{web\} \/>/)
  const wrapper = read('src/settings-pages/Page.jsx')
  assert.match(wrapper, /className="stg-section"/)
  assert.match(wrapper, /id=\{`stg-\$\{id\}`\}/)
  assert.match(wrapper, /aria-labelledby=\{`stg-title-\$\{id\}`\}/)
  assert.match(wrapper, /data-stg=\{id\}/)
  assert.match(wrapper, /hidden=\{hidden \|\| off\(id\)\}/)
  assert.match(wrapper, /<h2 className="stg-title" id=\{`stg-title-\$\{id\}`\}>\{title\}<\/h2>/)
  // A page with two parts a Machine keeps draws its picker once.
  assert.match(wrapper, /\{machineSection === id && machineControl\}/)
  assert.match(view, /const machineSection = sections\.find\(\(section\) => section\.group === page && section\.machine\)\?\.id/)
  assert.doesNotMatch(pages, /<Page\b[^>]*\smachine[\s=>]/)
  // The console's own pages are drawn in the same wrapper.
  for (const { id, label } of OWN_SETTINGS.sections) {
    assert.match(pages, new RegExp(`<Page\\s+id="${id}"\\s+title="${label}"`), `${id} has a page`)
  }
})

test("a feature tab's body is found by its folder and fenced off when it fails", () => {
  const half = read('src/features/settings-sections.jsx')
  assert.match(half, /import\.meta\.glob\('\.\/\*\/Settings\.jsx', \{ eager: true, import: 'default' \}\)/)
  assert.match(half, /FEATURE_SETTINGS\.owners\.get\(id\)/)
  assert.match(half, /<ComponentBoundary label=\{label\}>/)
  assert.match(half, /GLYPHS\[name\] \?\? GearSix/)
  // Group glyphs come from the same virtual module as the view glyphs.
  assert.match(read('vite.features.js'), /Object\.values\(settings\.icons\)/)
  assert.match(read('src/features/manifests.vite.js'), /import\.meta\.glob\('\.\/\*\/settings\.js', \{ eager: true \}\)/)
})

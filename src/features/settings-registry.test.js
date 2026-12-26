// The feature settings registry's own rules, on settings held in memory: what
// a settings.js must say, what it may not, the ids it may not take twice, and
// where its groups and tabs land. Nothing here reads src/features/;
// settings-wiring.test.js does.

import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'
import {
  DYNAMIC_KEY_PREFIXES,
  LAST_GROUPS,
  buildSettingsRegistry,
  placeGroups,
  placeSections,
  row,
  settingsProblems,
} from './settings-registry.js'
import { OWN_SETTINGS, SETTINGS_ENTRIES } from '../settings-search.js'

const settings = (folder = 'pulse', overrides = {}) => ({
  sections: [{ id: folder, label: 'Pulse', group: 'preferences', phone: true }],
  rows: [row(`${folder}-volume`, folder, 'Volume', 'How loud a cue plays.', ['audio'])],
  blurbs: { [folder]: 'What plays when a chat needs you.' },
  ...overrides,
})
const entry = (folder = 'pulse', overrides = {}, extra = {}) => ({
  folder,
  hasSettings: true,
  hasSettingsView: true,
  settings: settings(folder, overrides),
  ...extra,
})
const BUILT_IN = {
  groups: [{ id: 'chats' }, { id: 'preferences' }, { id: 'support' }],
  sections: [{ id: 'appearance', group: 'preferences' }, { id: 'diagnostics', group: 'support' }],
  keys: ['appearance-density', 'diagnostics-run'],
}
const problemsOf = (overrides, extra) => settingsProblems(entry('pulse', overrides, extra))
const says = (problems, pattern) => assert.ok(problems.some((line) => pattern.test(line)), problems.join(' | ') || '(no problems)')

test('complete settings pass, with or without the optional exports', () => {
  assert.deepEqual(problemsOf(), [])
  assert.deepEqual(problemsOf({ terms: { pulse: ['chime'] } }), [])
  assert.deepEqual(problemsOf({
    groups: [{ id: 'pulse', label: 'Pulse', detail: 'Cues and quiet hours', phoneDetail: 'Cues', icon: 'Bell' }],
    sections: [{ id: 'pulse', label: 'Pulse', group: 'pulse', phone: false, web: false, machine: true }],
  }), [])
  // The bundle cannot tell whether Settings.jsx is there, and says nothing.
  assert.deepEqual(settingsProblems({ folder: 'pulse', hasSettings: true, settings: settings() }), [])
  // A folder with neither file has nothing to check.
  assert.deepEqual(settingsProblems({ folder: 'pulse', hasSettings: false, hasSettingsView: false }), [])
})

test('row() makes the shape the settings search indexes', () => {
  const made = row('pulse-volume', 'pulse', 'Volume', 'How loud.', ['audio'])
  assert.deepEqual(Object.keys(made), Object.keys(SETTINGS_ENTRIES.find((e) => e.key === 'appearance-density')))
})

test('the exports a settings.js must have, and the ones it may not', () => {
  for (const key of ['sections', 'rows', 'blurbs']) {
    const own = settings()
    delete own[key]
    says(settingsProblems({ folder: 'pulse', hasSettings: true, hasSettingsView: true, settings: own }), new RegExp(`\`${key}\` is missing`))
  }
  says(problemsOf({ default: {} }), /`default` is not a settings export/)
  says(problemsOf({ sections: [] }), /`sections` must be a list of at least one tab/)
  says(problemsOf({ rows: {} }), /`rows` must be a list/)
  says(problemsOf({ blurbs: [] }), /`blurbs` must be an object/)
  says(problemsOf({ terms: [] }), /`terms` must be an object/)
  says(problemsOf({ groups: {} }), /`groups` must be a list/)
  for (const bad of [null, [], 'pulse']) {
    says(settingsProblems({ folder: 'pulse', hasSettings: true, settings: bad }), /needs named exports/)
  }
  says(settingsProblems({ folder: 'pulse', hasSettings: true, settingsError: 'Unexpected token' }), /could not be loaded \(Unexpected token\)/)
})

test('a section says what the rail needs, in the console voice', () => {
  const section = (fields) => problemsOf({ sections: [{ id: 'pulse', label: 'Pulse', group: 'preferences', phone: true, ...fields }] })
  for (const key of ['id', 'label', 'group', 'phone']) {
    const fields = { id: 'pulse', label: 'Pulse', group: 'preferences', phone: true }
    delete fields[key]
    says(problemsOf({ sections: [fields], rows: [], blurbs: key === 'id' ? {} : { pulse: 'A line.' } }), new RegExp(`\`${key}\` is missing`))
  }
  says(section({ colour: 'red' }), /`colour` is not a section field/)
  says(section({ label: 'Pulse \u2014 cues' }), /`label` must be/)
  says(section({ label: ' Pulse' }), /`label` must be/)
  says(section({ label: 'x'.repeat(33) }), /`label` must be/)
  says(section({ label: 'Harness cues' }), /says harness/)
  says(section({ phone: 'yes' }), /`phone` must be true or false/)
  says(section({ web: 1 }), /`web` must be true or false/)
  says(section({ machine: null }), /`machine` must be true or false/)
  says(section({ last: 'yes' }), /`last` must be true or false/)
  says(section({ group: '' }), /`group` must name a settings group/)
})

test("a feature's ids are its own: the folder name starts every one", () => {
  says(problemsOf({ sections: [{ id: 'cues', label: 'Cues', group: 'preferences', phone: true }], rows: [], blurbs: { cues: 'A line.' } }),
    /`id` "cues" must be "pulse" or start with "pulse-"/)
  says(problemsOf({ rows: [row('volume', 'pulse', 'Volume', 'How loud.', [])] }), /`key` must be .* start with "pulse-"/)
  says(problemsOf({ groups: [{ id: 'sounds', label: 'Sounds', detail: 'Cues', icon: 'Bell' }] }), /`id` "sounds" must be "pulse"/)
  says(settingsProblems(entry('Pulse_2')), /the folder name must be lowercase words/)
  // A row belongs to one of the feature's own tabs, never to the console's.
  says(problemsOf({ rows: [row('appearance-pulse', 'appearance', 'Pulse', 'A row.', [])] }), /"appearance" is not one of this feature's own sections/)
})

test("a feature's tab may not look like a row Settings builds from data", () => {
  for (const prefix of DYNAMIC_KEY_PREFIXES) {
    says(settingsProblems(entry(prefix)), /starts like the rows Settings builds from data/)
  }
})

test('every key shape settings-search.js builds from data is held back', () => {
  const source = readFileSync(new URL('../settings-search.js', import.meta.url), 'utf8')
  const prefixes = new Set([...source.matchAll(/key:\s*`([a-z]+)-\$\{/g)].map((m) => m[1]))
  assert.ok(prefixes.size >= 5, `read ${prefixes.size} prefixes`)
  // The Keyboard tab's rows are `keyboard-<action>`, built from the catalog.
  assert.match(source, /`keyboard-\$\{a\.id\}`/)
  prefixes.add('keyboard')
  const open = [...prefixes].filter((p) => !DYNAMIC_KEY_PREFIXES.includes(p))
  assert.deepEqual(open, [], `a feature could take ${open.join(', ')}`)
})

test('ids listed twice inside one feature are refused', () => {
  const twice = { id: 'pulse', label: 'Pulse', group: 'preferences', phone: true }
  says(problemsOf({ sections: [twice, { ...twice, label: 'Again' }] }), /`id` "pulse" is listed twice/)
  const volume = row('pulse-volume', 'pulse', 'Volume', 'How loud.', [])
  says(problemsOf({ rows: [volume, volume] }), /`key` "pulse-volume" is listed twice/)
  const group = { id: 'pulse', label: 'Pulse', detail: 'Cues', icon: 'Bell' }
  says(problemsOf({ groups: [group, group], sections: [{ ...twice, group: 'pulse' }] }), /`id` "pulse" is listed twice/)
})

test('a group a feature adds needs its glyph and at least one tab', () => {
  const group = (fields) => problemsOf({
    groups: [{ id: 'pulse', label: 'Pulse', detail: 'Cues', icon: 'Bell', ...fields }],
    sections: [{ id: 'pulse', label: 'Pulse', group: 'pulse', phone: true }],
  })
  says(group({ icon: 'bell' }), /`icon` must be a Phosphor icon name/)
  says(group({ icon: undefined }), /`icon` must be a Phosphor icon name/)
  says(group({ detail: '' }), /`detail` must be/)
  says(group({ label: 'Harnesses' }), /says harness/)
  says(group({ order: 1 }), /`order` is not a group field/)
  says(problemsOf({ groups: [{ id: 'pulse', label: 'Pulse', detail: 'Cues', icon: 'Bell' }] }), /group "pulse" holds no section/)
})

test('rows, blurbs and terms are checked like the console\'s own', () => {
  const one = (fields) => problemsOf({ rows: [{ ...row('pulse-volume', 'pulse', 'Volume', 'How loud.', []), ...fields }] })
  says(one({ label: '' }), /`label` must be/)
  says(one({ detail: '' }), /`detail` must be/)
  says(one({ detail: 'Picks the harness.' }), /`detail` says harness/)
  says(one({ terms: 'audio' }), /`terms` must be a list/)
  says(one({ terms: [''] }), /`terms` must be a list/)
  says(one({ hint: 'x' }), /`hint` is not a row field/)
  says(problemsOf({ blurbs: {} }), /blurbs: "pulse" has no line/)
  says(problemsOf({ blurbs: { pulse: 'A line.', other: 'B.' } }), /blurbs: "other" is not one of this feature's own sections/)
  says(problemsOf({ blurbs: { pulse: 'A \u2014 line.' } }), /blurbs: "pulse" must be/)
  says(problemsOf({ terms: { other: ['x'] } }), /terms: "other" is not one of this feature's own sections/)
  says(problemsOf({ terms: { pulse: 'chime' } }), /terms: "pulse" must be a list/)
})

test('Settings.jsx and settings.js come as a pair', () => {
  says(problemsOf({}, { hasSettingsView: false }), /src\/features\/pulse\/Settings\.jsx: is missing/)
  says(settingsProblems({ folder: 'pulse', hasSettings: false, hasSettingsView: true }), /Settings\.jsx: has no settings\.js/)
})

test("ids the console's own settings hold are refused", () => {
  const clash = (overrides, folder = 'pulse') => buildSettingsRegistry([entry(folder, overrides)], BUILT_IN)
  // A section or a row taking a built-in id, or a group taking a built-in group.
  let built = clash({}, 'appearance')
  says(built.problems, /section "appearance" is taken by Settings/)
  assert.deepEqual(built.sections, [])
  built = buildSettingsRegistry([entry('diagnostics-run', {
    sections: [{ id: 'diagnostics-run', label: 'Run', group: 'support', phone: true }],
    rows: [],
    blurbs: { 'diagnostics-run': 'A line.' },
  })], BUILT_IN)
  says(built.problems, /section "diagnostics-run" is taken by Settings/)
  built = buildSettingsRegistry([entry('appearance', {
    sections: [{ id: 'appearance-more', label: 'More', group: 'preferences', phone: true }],
    rows: [row('appearance-more-density', 'appearance-more', 'Density', 'A row.', [])],
    blurbs: { 'appearance-more': 'A line.' },
  })], { ...BUILT_IN, keys: [...BUILT_IN.keys, 'appearance-more-density'] })
  says(built.problems, /row "appearance-more-density" is taken by Settings/)
  built = clash({
    groups: [{ id: 'pulse', label: 'Pulse', detail: 'Cues', icon: 'Bell' }],
    sections: [{ id: 'pulse', label: 'Pulse', group: 'pulse', phone: true }],
  })
  assert.deepEqual(built.problems, [])
  built = buildSettingsRegistry([entry('pulse', {
    groups: [{ id: 'pulse', label: 'Pulse', detail: 'Cues', icon: 'Bell' }],
    sections: [{ id: 'pulse', label: 'Pulse', group: 'pulse', phone: true }],
  })], { ...BUILT_IN, groups: [...BUILT_IN.groups, { id: 'pulse' }] })
  says(built.problems, /group "pulse" is taken by Settings/)
  // A tab in a group nobody declares.
  says(clash({ sections: [{ id: 'pulse', label: 'Pulse', group: 'sounds', phone: true }] }).problems, /names group "sounds", which no one declares/)
})

test("the real console's own ids are all held back", () => {
  for (const section of OWN_SETTINGS.sections) {
    const built = buildSettingsRegistry([entry(section.id)], OWN_SETTINGS)
    if (DYNAMIC_KEY_PREFIXES.some((p) => section.id === p || section.id.startsWith(`${p}-`))) continue
    says(built.problems, new RegExp(`section "${section.id}" is taken by Settings`))
  }
  assert.ok(OWN_SETTINGS.keys.includes('appearance-density'))
  assert.ok(OWN_SETTINGS.keys.some((key) => key.startsWith('keyboard-')))
})

test('between two features the first folder keeps an id and the second is left out whole', () => {
  const other = entry('pulse-more', {
    sections: [
      { id: 'pulse-more', label: 'More', group: 'preferences', phone: true },
      { id: 'pulse-more-x', label: 'Extra', group: 'preferences', phone: true },
    ],
    rows: [row('pulse-more-x-volume', 'pulse-more-x', 'Volume', 'A row.', [])],
    blurbs: { 'pulse-more': 'A line.', 'pulse-more-x': 'A line.' },
  })
  const taker = entry('pulse', {
    sections: [
      { id: 'pulse', label: 'Pulse', group: 'preferences', phone: true },
      { id: 'pulse-more-x', label: 'Taken', group: 'preferences', phone: true },
    ],
    rows: [],
    blurbs: { pulse: 'A line.', 'pulse-more-x': 'A line.' },
  })
  // Given in either order, folder order decides.
  for (const entries of [[other, taker], [taker, other]]) {
    const built = buildSettingsRegistry(entries, BUILT_IN)
    assert.deepEqual(built.features.map((f) => f.folder), ['pulse'])
    says(built.problems, /src\/features\/pulse-more\/settings\.js: section "pulse-more-x" is taken by src\/features\/pulse/)
    assert.deepEqual(built.sections.map((s) => s.id), ['pulse', 'pulse-more-x'])
    assert.deepEqual(built.rows, [], 'none of the second feature\'s rows join')
  }
})

test('a feature that fails is left out whole and the others still join', () => {
  const bad = entry('alpha', { blurbs: {} })
  const good = entry('beta')
  const built = buildSettingsRegistry([good, bad], BUILT_IN)
  assert.deepEqual(built.features.map((f) => f.folder), ['beta'])
  says(built.problems, /alpha\/settings\.js: blurbs: "alpha" has no line/)
  assert.deepEqual(built.rows.map((r) => r.key), ['beta-volume'])
  assert.equal(built.owners.get('beta'), 'beta')
  assert.equal(built.owners.has('alpha'), false)
})

test('a feature may put its tab in a group another feature adds', () => {
  const host = entry('alpha', {
    groups: [{ id: 'alpha', label: 'Alpha', detail: 'Cues', icon: 'Bell' }],
    sections: [{ id: 'alpha', label: 'Alpha', group: 'alpha', phone: true }],
    rows: [],
    blurbs: { alpha: 'A line.' },
  })
  const guest = entry('beta', { sections: [{ id: 'beta', label: 'Beta', group: 'alpha', phone: true }] })
  const built = buildSettingsRegistry([guest, host], BUILT_IN)
  assert.deepEqual(built.problems, [])
  assert.deepEqual(built.sections.map((s) => [s.id, s.group]), [['alpha', 'alpha'], ['beta', 'alpha']])
  assert.deepEqual(built.icons, { alpha: 'Bell' })
})

test('what joins is normalised and frozen: web defaults on, machine off', () => {
  const built = buildSettingsRegistry([entry('pulse', { terms: { pulse: ['chime'] } })], BUILT_IN)
  assert.deepEqual(built.sections, [{ id: 'pulse', label: 'Pulse', group: 'preferences', phone: true, web: true, machine: false, last: false }])
  assert.deepEqual(built.blurbs, { pulse: 'What plays when a chat needs you.' })
  assert.deepEqual(built.terms, { pulse: ['chime'] })
  const marked = buildSettingsRegistry([entry('pulse', { rows: [row('pulse-volume', 'pulse', 'Cue volume', 'How loud.', [], 'desktop')] })], BUILT_IN)
  assert.equal(marked.rows[0].only, 'desktop', 'where a row is drawn survives the join')
  assert.ok(Object.isFrozen(built.sections[0]) && Object.isFrozen(built.rows[0].terms) && Object.isFrozen(built.terms.pulse))
  // Folders that carry no settings at all are not the settings registry's.
  assert.deepEqual(buildSettingsRegistry([{ folder: 'view-only', hasManifest: true, hasSettings: false }]).problems, [])
})

test('ordering: new groups go before the last ones, new tabs after the group\'s own', () => {
  const own = [{ id: 'chats' }, { id: 'preferences' }, ...LAST_GROUPS.map((id) => ({ id }))]
  const placed = placeGroups(own, [{ id: 'a', icon: 'Bell' }, { id: 'b', icon: 'Bell' }])
  assert.deepEqual(placed.map((g) => g.id), ['chats', 'preferences', 'a', 'b', ...LAST_GROUPS])
  assert.equal(Object.hasOwn(placed[2], 'icon'), false, 'the glyph lives in CATEGORY_ICONS, not the group')
  assert.deepEqual(placeGroups([{ id: 'chats' }], [{ id: 'a' }]).map((g) => g.id), ['chats', 'a'])

  const sections = placeSections(
    placed,
    [{ id: 'new-tasks', group: 'chats' }, { id: 'appearance', group: 'preferences' }, { id: 'startup', group: 'preferences' }, { id: 'diagnostics', group: 'support' }],
    [{ id: 'b', group: 'b' }, { id: 'pulse', group: 'preferences' }, { id: 'a', group: 'a' }, { id: 'zed', group: 'chats' }],
  )
  assert.deepEqual(sections.map((s) => s.id), ['new-tasks', 'zed', 'appearance', 'startup', 'pulse', 'a', 'b', 'diagnostics'])
  // A tab that says so closes its group, after the folders that come later.
  assert.deepEqual(
    placeSections([{ id: 'g' }], [{ id: 'own', group: 'g' }], [{ id: 'end', group: 'g', last: true }, { id: 'later', group: 'g' }]).map((s) => s.id),
    ['own', 'later', 'end'],
  )
})

test('features join in folder order, and tabs keep the order a feature lists them in', () => {
  const two = entry('zeta', {
    sections: [
      { id: 'zeta-b', label: 'B', group: 'preferences', phone: true },
      { id: 'zeta-a', label: 'A', group: 'preferences', phone: true },
    ],
    rows: [],
    blurbs: { 'zeta-a': 'A line.', 'zeta-b': 'A line.' },
  })
  const built = buildSettingsRegistry([two, entry('alpha')], BUILT_IN)
  assert.deepEqual(built.sections.map((s) => s.id), ['alpha', 'zeta-b', 'zeta-a'])
  assert.deepEqual(built.features.map((f) => f.folder), ['alpha', 'zeta'])
})

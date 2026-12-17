// The feature views registry's own rules, on manifests held in memory: what a
// manifest must say, what it may not, and every list the console derives from
// the ones that pass. Nothing here reads src/features/; features.test.js does.

import assert from 'node:assert/strict'
import test from 'node:test'
import { MANIFEST_FIELDS, RESERVED_VIEW_IDS, buildFeatureRegistry, manifestProblems } from './registry.js'

const manifest = (overrides = {}) => ({
  id: 'pulse',
  label: 'Pulse',
  icon: 'Pulse',
  terms: ['status', 'services'],
  group: 'Work',
  tile: true,
  shortcut: { keys: 'Mod+Alt+Shift+U' },
  mobileScoped: true,
  web: true,
  paired: false,
  directHidden: true,
  popup: false,
  smoke: { palette: true },
  ...overrides,
})
const entry = (overrides = {}, extra = {}) => ({ folder: overrides.id ?? 'pulse', manifest: manifest(overrides), hasView: true, ...extra })

test('a complete manifest passes', () => {
  assert.deepEqual(manifestProblems(entry()), [])
  // The bundle cannot tell whether View.jsx exists, and says nothing.
  assert.deepEqual(manifestProblems({ folder: 'pulse', manifest: manifest() }), [])
})

test('every field is required, and a missing one fails by name', () => {
  for (const field of MANIFEST_FIELDS) {
    const m = manifest()
    delete m[field]
    const problems = manifestProblems({ folder: 'pulse', manifest: m, hasView: true })
    assert.ok(problems.some((line) => line.includes(`\`${field}\` is missing`)), `${field}: ${problems.join(' | ')}`)
  }
})

test('a manifest that is not a plain object, or could not load, fails', () => {
  for (const bad of [undefined, null, [], 'pulse', 3]) {
    assert.match(manifestProblems({ folder: 'pulse', manifest: bad })[0], /default export that is a plain object/)
  }
  assert.match(manifestProblems({ folder: 'pulse', manifest: undefined, error: 'Unexpected token' })[0], /could not be loaded \(Unexpected token\)/)
})

test('a bad value in any field fails, and says which field', () => {
  const cases = [
    ['id', { id: 'Pulse' }, 'Pulse'],
    ['id', { id: 'pulse_board' }, 'pulse_board'],
    ['id', { id: '-pulse' }, '-pulse'],
    ['id', { id: 'a'.repeat(33) }, 'a'.repeat(33)],
    ['id', { id: 'board' }, 'board'],
    ['label', { label: '' }],
    ['label', { label: ' Pulse' }],
    ['label', { label: 'Pulse \u2014 live' }],
    ['label', { label: 'x'.repeat(33) }],
    ['label', { label: 'Harness status' }],
    ['label', { label: 7 }],
    ['icon', { icon: 'pulse' }],
    ['icon', { icon: 'ph-pulse' }],
    ['icon', { icon: null }],
    ['terms', { terms: 'status' }],
    ['terms', { terms: [''] }],
    ['terms', { terms: ['ok', 3] }],
    ['group', { group: 'Other' }],
    ['group', { group: 'work' }],
    ['tile', { tile: 'yes' }],
    ['web', { web: 1 }],
    ['paired', { paired: null }],
    ['directHidden', { directHidden: 'no' }],
    ['popup', { popup: undefined }],
    ['shortcut', { shortcut: 'Mod+U' }],
    ['shortcut', { shortcut: {} }],
    ['shortcut', { shortcut: { keys: 'Mod+' } }],
    ['shortcut', { shortcut: { keys: 5 } }],
    ['shortcut', { shortcut: { keys: null, scope: 'global' } }],
    ['mobileScoped', { mobileScoped: 'machine' }],
    ['mobileScoped', { mobileScoped: null }],
    ['smoke', { smoke: {} }],
    ['smoke', { smoke: { palette: false } }],
    ['smoke', { smoke: { match: '  ' } }],
    ['smoke', { smoke: { skip: '' } }],
    ['smoke', { smoke: { palette: true, skip: 'both' } }],
    ['smoke', { smoke: null }],
  ]
  for (const [field, overrides, folder] of cases) {
    const problems = manifestProblems({ folder: folder ?? 'pulse', manifest: manifest(overrides), hasView: true })
    assert.ok(
      problems.some((line) => line.includes(`\`${field}\``)),
      `${JSON.stringify(overrides)} should fail on ${field}: ${problems.join(' | ') || 'it passed'}`,
    )
  }
})

test('the id must be the folder, and never one of the console views', () => {
  assert.match(manifestProblems(entry({}, { folder: 'heartbeat' })).join('\n'), /"pulse" but the folder is "heartbeat"/)
  for (const id of RESERVED_VIEW_IDS) {
    assert.match(manifestProblems(entry({ id })).join('\n'), /one of the console's own views/, id)
  }
})

test('unknown fields fail, so a typo never quietly does nothing', () => {
  const problems = manifestProblems({ folder: 'pulse', manifest: { ...manifest(), mobilescoped: true }, hasView: true })
  assert.deepEqual(problems, ['src/features/pulse/manifest.js: `mobilescoped` is not a manifest field'])
})

test('fields that only mean something together are checked together', () => {
  assert.match(manifestProblems(entry({ web: false, paired: true })).join('\n'), /`paired` needs `web`/)
  assert.match(manifestProblems(entry({ tile: false, directHidden: true })).join('\n'), /`directHidden` hides a sidebar tile/)
  assert.match(manifestProblems(entry({}, { hasView: false })).join('\n'), /src\/features\/pulse\/View\.jsx: is missing/)
})

test('the registry derives every console list from the manifests that pass', () => {
  const registry = buildFeatureRegistry([
    entry({ id: 'zeta', label: 'Zeta', group: 'Setup', tile: false, directHidden: false, shortcut: null, web: false, smoke: { skip: 'needs a microphone' } }),
    entry({ id: 'pulse', paired: true }),
    entry({ id: 'glance', label: 'Glance', icon: 'Eye', terms: [], group: null, tile: true, shortcut: { keys: null }, popup: true, directHidden: false, smoke: { match: "x.title === 'Glance'" } }),
  ])
  assert.deepEqual(registry.problems, [])
  // Folder order, the same in Node and in the bundle.
  assert.deepEqual(registry.ids, ['glance', 'pulse', 'zeta'])
  assert.deepEqual(registry.webIds, ['glance', 'pulse'])
  assert.deepEqual(registry.pairedIds, ['pulse'])
  assert.deepEqual(registry.popupIds, ['glance'])
  assert.deepEqual(registry.directHidden, ['pulse'])
  assert.deepEqual(registry.labels, { glance: 'Glance', pulse: 'Pulse', zeta: 'Zeta' })
  assert.deepEqual(registry.terms, { glance: [], pulse: ['status', 'services'], zeta: ['status', 'services'] })
  assert.deepEqual(registry.tiles, { glance: 'Glance', pulse: 'Pulse' })
  assert.deepEqual(registry.groups, { Work: [{ id: 'pulse', label: 'Pulse' }], Setup: [{ id: 'zeta', label: 'Zeta' }] })
  assert.deepEqual(registry.actions, [
    { id: 'view-glance', group: 'navigation', label: 'Glance', keys: null, navigates: true },
    { id: 'view-pulse', group: 'navigation', label: 'Pulse', keys: 'Mod+Alt+Shift+U', navigates: true },
  ])
  assert.deepEqual(registry.smoke, [
    { name: 'glance', label: 'Glance', hash: '#glance', popup: true, match: "x.title === 'Glance'" },
    { name: 'pulse', label: 'Pulse', hash: '#pulse', popup: false, palette: true },
    { name: 'zeta', label: 'Zeta', hash: '#zeta', popup: false, skip: 'needs a microphone' },
  ])
  assert.equal(registry.byId.get('pulse').label, 'Pulse')
  assert.equal(registry.byId.has('board'), false)
})

test('a bad folder is left out with its reasons, and the rest still load', () => {
  const registry = buildFeatureRegistry([
    entry({ id: 'pulse' }),
    { folder: 'broken', manifest: { id: 'broken' }, hasView: true },
    entry({ id: 'zoom', label: 'Zoom', shortcut: { keys: 'Mod+Alt+Shift+U' }, directHidden: false }),
  ])
  assert.deepEqual(registry.ids, ['pulse'])
  assert.ok(registry.problems.some((line) => line.startsWith('src/features/broken/manifest.js: `label` is missing')))
  // Two views cannot share a default key: the first by folder order keeps it.
  assert.ok(registry.problems.includes("src/features/zoom/manifest.js: `shortcut` Mod+Alt+Shift+U is also pulse's"), registry.problems.join('\n'))
})

test('the registry and the manifests it holds are frozen', () => {
  const registry = buildFeatureRegistry([entry()])
  assert.ok(Object.isFrozen(registry))
  assert.ok(Object.isFrozen(registry.features[0]))
  assert.ok(Object.isFrozen(registry.features[0].terms))
  assert.ok(Object.isFrozen(registry.actions))
  assert.ok(Object.isFrozen(registry.groups.Work))
  assert.deepEqual(buildFeatureRegistry().ids, [])
})

test('a folder with settings only is not a view; one with nothing is a problem', () => {
  const settingsOnly = { folder: 'cues', hasManifest: false, hasView: false, hasSettings: true }
  const built = buildFeatureRegistry([settingsOnly, entry()])
  assert.deepEqual(built.problems, [])
  assert.deepEqual(built.ids, ['pulse'])
  // In the bundle hasView is unknown, and a folder with settings only is still skipped.
  assert.deepEqual(buildFeatureRegistry([{ folder: 'cues', hasManifest: false, hasSettings: true }]).problems, [])
  // A View.jsx without its manifest, or a folder with neither view nor settings.
  for (const folder of [
    { folder: 'cues', hasManifest: false, hasView: true, hasSettings: true },
    { folder: 'cues', hasManifest: false, hasView: false, hasSettings: false },
  ]) {
    assert.match(buildFeatureRegistry([folder]).problems[0], /src\/features\/cues\/manifest\.js: is missing; a feature folder holds a view/)
  }
})

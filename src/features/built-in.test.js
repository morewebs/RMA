import assert from 'node:assert/strict'
import test from 'node:test'
import { existsSync } from 'node:fs'
import { buildPluginRegistry, pluginProblems } from './built-in-registry.js'
import { BUILT_IN_KEY, createBuiltInStore } from './built-in-store.js'
import { BUILT_IN, featureOn } from './built-in.js'
import { readFeatureFolders } from './manifests.node.js'
import { CUES } from './sounds/cues.js'
import { KINDS } from './notify/kinds.js'

const plugin = { name: 'Pulse', description: 'A pulse.', icon: 'Pulse', on: true, desktop: false, kinds: [], cues: [] }
const entry = (folder, more = {}) => ({ folder, hasPlugin: true, plugin: { ...plugin, ...more } })
const memory = (start = {}) => {
  const kept = new Map(Object.entries(start))
  return { getItem: (key) => kept.get(key) ?? null, setItem: (key, value) => kept.set(key, value) }
}

test('a plugin.js needs every field in its shape, and nothing else', () => {
  assert.deepEqual(pluginProblems(entry('pulse')), [])
  assert.deepEqual(pluginProblems({ folder: 'plain', hasPlugin: false, hasPluginView: false }), [])
  for (const key of Object.keys(plugin)) {
    const { [key]: gone, ...rest } = plugin
    assert.match(pluginProblems({ folder: 'pulse', hasPlugin: true, plugin: rest }).join('\n'), new RegExp(`\`${key}\` is missing`))
  }
  for (const wrong of [{ name: '' }, { name: 'A harness' }, { description: 'One \u2014 two' }, { icon: 'timer' }, { on: 1 }, { desktop: null }, { kinds: 'focus' }, { extra: 1 }]) {
    assert.equal(pluginProblems(entry('pulse', wrong)).length, 1, JSON.stringify(wrong))
  }
  assert.match(pluginProblems({ folder: 'pulse', hasPlugin: false, hasPluginView: true })[0], /has no plugin\.js/)
})

test('one owner for each notification kind and sound', () => {
  const built = buildPluginRegistry([entry('b', { kinds: ['focus'] }), entry('a', { kinds: ['focus'], cues: ['phase'] })])
  assert.deepEqual(built.plugins.map(({ id }) => id), ['a'])
  assert.match(built.problems[0], /"focus" belongs to a/)
  assert.equal(built.kinds.get('focus'), 'a')
  assert.equal(built.cues.get('phase'), 'a')
})

test('a choice is kept, and one nobody made follows the default', () => {
  const registry = buildPluginRegistry([entry('a'), entry('b', { on: false })])
  const storage = memory()
  const store = createBuiltInStore({ registry, storage })
  assert.deepEqual(store.read(), { a: true, b: false })
  let told = 0
  const stop = store.subscribe(() => { told += 1 })
  assert.equal(store.set('a', false), true)
  assert.equal(told, 1)
  assert.deepEqual(store.read(), { a: false, b: false })
  assert.equal(store.read(), store.read(), 'one object until something changes')
  assert.equal(storage.getItem(BUILT_IN_KEY), '{"a":false}', 'only what the person chose')
  stop()
  // The next start, with a default that changed under it.
  const later = buildPluginRegistry([entry('a'), entry('b')])
  assert.deepEqual(createBuiltInStore({ registry: later, storage }).read(), { a: false, b: true })
})

test('a choice for a plugin this version lacks survives', () => {
  const storage = memory({ [BUILT_IN_KEY]: '{"newer":false}' })
  createBuiltInStore({ registry: buildPluginRegistry([entry('a')]), storage }).set('a', false)
  assert.deepEqual(JSON.parse(storage.getItem(BUILT_IN_KEY)), { newer: false, a: false })
})

test('damaged or refusing storage leaves the defaults, and a switch says so', () => {
  const registry = buildPluginRegistry([entry('a')])
  for (const raw of ['{', '[]', '"x"', '{"a":"no"}']) {
    assert.deepEqual(createBuiltInStore({ registry, storage: memory({ [BUILT_IN_KEY]: raw }) }).read(), { a: true }, raw)
  }
  const refusing = { getItem: () => null, setItem: () => { throw new Error('full') } }
  assert.equal(createBuiltInStore({ registry, storage: refusing }).set('a', false), false)
  assert.equal(createBuiltInStore({ registry }).set('a', false), false)
  assert.equal(createBuiltInStore({ registry, storage: memory() }).set('unknown', false), false)
})

test('every plugin.js under src/features passes and names real things', async () => {
  const built = buildPluginRegistry(await readFeatureFolders())
  assert.deepEqual(built.problems, [], built.problems.join('\n'))
  assert.deepEqual(BUILT_IN.plugins, built.plugins)
  for (const { id, icon, kinds, cues } of built.plugins) {
    assert.ok(existsSync(new URL(`../../node_modules/@phosphor-icons/react/dist/csr/${icon}.es.js`, import.meta.url)), `${id}: ${icon}`)
    for (const kind of kinds) assert.ok(KINDS.some((each) => each.id === kind), `${id}: ${kind}`)
    for (const cue of cues) assert.ok(CUES.some((each) => each.name === cue), `${id}: ${cue}`)
  }
})

test('the Focus timer is one, on until someone turns it off', () => {
  const focus = BUILT_IN.byId.get('focus')
  assert.equal(focus.on, true)
  assert.equal(focus.desktop, true)
  assert.deepEqual([focus.kinds, focus.cues], [['focus'], ['phase']])
  assert.equal(featureOn('focus'), true)
  assert.equal(featureOn('notify'), true, 'a feature that is no plugin is always on')
})

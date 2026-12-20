// The Vite plugin behind the feature views registry (vite.features.js): it
// turns the icon names in the manifests into named Phosphor imports, and a
// build stops while any manifest fails the registry's checks.

import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import test from 'node:test'
import { featureIconsSource, featureViews } from '../vite.features.js'
import { OWN_SETTINGS } from '../src/settings-search.js'

const fixtures = fileURLToPath(new URL('./fixtures/feature-views/', import.meta.url))

test('the virtual module imports exactly the glyphs the manifests name', async () => {
  const { problems, code } = await featureIconsSource(fixtures)
  assert.deepEqual(problems, [])
  assert.equal(code, "export { AppWindow, Cube } from '@phosphor-icons/react'\n")
})

test('with no feature folder the module is empty, not missing', async (t) => {
  const empty = await mkdtemp(join(tmpdir(), 'rma-features-'))
  t.after(() => rm(empty, { recursive: true, force: true }))
  assert.deepEqual(await featureIconsSource(empty), { problems: [], code: 'export {}\n' })
  assert.deepEqual(await featureIconsSource(join(empty, 'absent')), { problems: [], code: 'export {}\n' })
})

test('a build stops on a bad manifest; the dev server warns and goes on', async (t) => {
  const root = await mkdtemp(join(tmpdir(), 'rma-features-'))
  t.after(() => rm(root, { recursive: true, force: true }))
  await mkdir(join(root, 'src', 'features', 'loose'), { recursive: true })
  await writeFile(join(root, 'src', 'features', 'loose', 'manifest.js'), "export default { id: 'loose' }\n")

  const run = async (command) => {
    const plugin = featureViews()
    plugin.configResolved({ root, command })
    const said = { error: null, warn: null }
    const context = {
      error: (message) => {
        said.error = message
        throw new Error(message)
      },
      warn: (message) => {
        said.warn = message
      },
    }
    assert.equal(plugin.resolveId('virtual:feature-icons'), '\0virtual:feature-icons')
    assert.equal(plugin.resolveId('./App.jsx'), undefined)
    let code = null
    try {
      code = await plugin.load.call(context, '\0virtual:feature-icons')
    } catch {
      /* the build's refusal, read from `said` */
    }
    return { ...said, code }
  }

  const build = await run('build')
  assert.match(build.error, /Feature folders need fixing:\nsrc\/features\/loose\/manifest\.js: `label` is missing/)
  assert.match(build.error, /src\/features\/loose\/View\.jsx: is missing/)
  const serve = await run('serve')
  assert.equal(serve.error, null)
  assert.match(serve.warn, /`label` is missing/)
  assert.equal(serve.code, 'export {}\n')
})

const settingsFixtures = fileURLToPath(new URL('./fixtures/feature-settings/', import.meta.url))

test("the virtual module also imports the glyphs of a feature's settings groups", async () => {
  const { problems, code } = await featureIconsSource(settingsFixtures, { ownSettings: OWN_SETTINGS })
  assert.deepEqual(problems, [])
  assert.equal(code, "export { Bell, Cube } from '@phosphor-icons/react'\n")
})

test("a build stops on a bad settings.js or one that repeats the console's own ids", async (t) => {
  const root = await mkdtemp(join(tmpdir(), 'rma-features-'))
  t.after(() => rm(root, { recursive: true, force: true }))
  const dir = join(root, 'src', 'features', 'cues')
  await mkdir(dir, { recursive: true })
  await writeFile(join(dir, 'settings.js'), [
    "export const sections = [{ id: 'cues', label: 'Cues', group: 'preferences', phone: true }]",
    'export const rows = []',
    'export const blurbs = {}',
    '',
  ].join('\n'))
  const loose = await featureIconsSource(join(root, 'src', 'features'))
  assert.match(loose.problems.join('\n'), /src\/features\/cues\/settings\.js: blurbs: "cues" has no line/)
  assert.match(loose.problems.join('\n'), /src\/features\/cues\/Settings\.jsx: is missing/)

  await writeFile(join(dir, 'settings.js'), [
    "export const sections = [{ id: 'cues', label: 'Cues', group: 'preferences', phone: true }]",
    'export const rows = []',
    "export const blurbs = { cues: 'A line.' }",
    '',
  ].join('\n'))
  await writeFile(join(dir, 'Settings.jsx'), 'export default {}\n')
  const ownSettings = { groups: [{ id: 'preferences' }], sections: [{ id: 'cues', group: 'preferences' }], keys: [] }
  // A file edited in place, read again as the dev server does.
  const taken = await featureIconsSource(join(root, 'src', 'features'), { ownSettings, fresh: true })
  assert.deepEqual(taken.problems, ['src/features/cues/settings.js: section "cues" is taken by Settings'])

  // The plugin itself, on a root of its own (Node keeps a module it has read).
  const other = await mkdtemp(join(tmpdir(), 'rma-features-'))
  t.after(() => rm(other, { recursive: true, force: true }))
  await mkdir(join(other, 'src', 'features', 'cues'), { recursive: true })
  for (const name of ['settings.js', 'Settings.jsx']) {
    await writeFile(join(other, 'src', 'features', 'cues', name), readFileSync(join(dir, name)))
  }
  const plugin = featureViews()
  plugin.configResolved({ root: other, command: 'build' })
  let said = null
  await assert.rejects(plugin.load.call({ error: (message) => { said = message; throw new Error(message) }, warn() {} }, '\0virtual:feature-icons'))
  // This root has no settings search of its own, so only the group check speaks.
  assert.match(said, /Feature folders need fixing:\nsrc\/features\/cues\/settings\.js: section "cues" names group "preferences", which no one declares/)
})

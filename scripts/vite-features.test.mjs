// The Vite plugin behind the feature views registry (vite.features.js): it
// turns the icon names in the manifests into named Phosphor imports, and a
// build stops while any manifest fails the registry's checks.

import assert from 'node:assert/strict'
import { mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import test from 'node:test'
import { featureIconsSource, featureViews } from '../vite.features.js'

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
  assert.match(build.error, /Feature views need fixing:\nsrc\/features\/loose\/manifest\.js: `label` is missing/)
  assert.match(build.error, /src\/features\/loose\/View\.jsx: is missing/)
  const serve = await run('serve')
  assert.equal(serve.error, null)
  assert.match(serve.warn, /`label` is missing/)
  assert.equal(serve.code, 'export {}\n')
})

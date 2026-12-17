// Feature views (src/features/<id>/, see docs/feature-views.md) name their
// Phosphor icon in manifest.js as a string, so a manifest stays plain data
// that Node can read too. This plugin serves virtual:feature-icons, one module
// of named imports for exactly those names, which keeps the icon set
// tree-shaken. It also refuses to build while a manifest fails the registry's
// checks, and reloads the dev page when a manifest is added, edited or
// removed (View.jsx edits stay with React's own refresh).

import { join, relative, sep } from 'node:path'
import { buildFeatureRegistry } from './src/features/registry.js'
import { readFeatureFolders } from './src/features/manifests.node.js'

const ID = 'virtual:feature-icons'
const RESOLVED = `\0${ID}`

// The virtual module's source for the feature folders under `dir`, and what
// kept any of them out.
export async function featureIconsSource(dir, { fresh = false } = {}) {
  const registry = buildFeatureRegistry(await readFeatureFolders(dir, { fresh }))
  const names = [...new Set(registry.features.map((f) => f.icon))].sort()
  return {
    problems: registry.problems,
    code: names.length ? `export { ${names.join(', ')} } from '@phosphor-icons/react'\n` : 'export {}\n',
  }
}

export function featureViews() {
  let dir = null
  let serving = false
  return {
    name: 'rma-feature-views',
    configResolved(config) {
      dir = join(config.root, 'src', 'features')
      serving = config.command === 'serve'
    },
    resolveId(id) {
      return id === ID ? RESOLVED : undefined
    },
    async load(id) {
      if (id !== RESOLVED) return undefined
      const { problems, code } = await featureIconsSource(dir, { fresh: serving })
      if (problems.length) {
        const message = `Feature views need fixing:\n${problems.join('\n')}`
        // A build stops; the dev server keeps going without the broken view,
        // and the console says which one it left out.
        if (!serving) this.error(message)
        this.warn(message)
      }
      return code
    },
    configureServer(server) {
      const touched = (file) => {
        const parts = relative(dir, file).split(sep)
        if (parts.length !== 2 || parts[0].startsWith('.') || parts[1] !== 'manifest.js') return
        const graph = server.environments?.client?.moduleGraph ?? server.moduleGraph
        const module = graph?.getModuleById(RESOLVED)
        if (module) graph.invalidateModule(module)
        server.ws.send({ type: 'full-reload' })
      }
      for (const event of ['add', 'change', 'unlink']) server.watcher.on(event, touched)
    },
  }
}

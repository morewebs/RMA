// Feature views (src/features/<id>/, see docs/feature-views.md) name their
// Phosphor icon in manifest.js as a string, and so does a settings group a
// feature adds in settings.js (docs/feature-settings.md) and a built-in plugin's
// plugin.js (docs/plugins/built-in.md), so all stay plain data that Node can
// read too. This plugin serves virtual:feature-icons, one module of named imports for exactly those names, which keeps the icon set
// tree-shaken. It also refuses to build while one of those files fails its
// registry's checks, and reloads the dev page when one is added, edited or removed (View.jsx and Settings.jsx edits stay with React's own
// refresh).

import { existsSync } from 'node:fs'
import { join, relative, sep } from 'node:path'
import { pathToFileURL } from 'node:url'
import { buildFeatureRegistry } from './src/features/registry.js'
import { buildPluginRegistry } from './src/features/built-in-registry.js'
import { buildSettingsRegistry } from './src/features/settings-registry.js'
import { readFeatureFolders } from './src/features/manifests.node.js'

const ID = 'virtual:feature-icons'
const RESOLVED = `\0${ID}`

// The virtual module's source for the feature folders under `dir`, and what
// kept any of them out. `ownSettings` is the console's own settings lists
// (OWN_SETTINGS in src/settings-search.js), which a feature's tabs may not
// repeat.
export async function featureIconsSource(dir, { fresh = false, ownSettings = {} } = {}) {
  const entries = await readFeatureFolders(dir, { fresh })
  const views = buildFeatureRegistry(entries)
  const settings = buildSettingsRegistry(entries, ownSettings)
  const plugins = buildPluginRegistry(entries)
  const names = [...new Set([...views.features.map((f) => f.icon), ...Object.values(settings.icons), ...plugins.plugins.map((p) => p.icon)])].sort()
  return {
    problems: [...views.problems, ...settings.problems, ...plugins.problems],
    code: names.length ? `export { ${names.join(', ')} } from '@phosphor-icons/react'\n` : 'export {}\n',
  }
}

// The console's own settings lists, read from the project being built. Node
// loads the file as it is; a root with no settings search has none to repeat.
async function ownSettingsAt(root) {
  const file = join(root, 'src', 'settings-search.js')
  if (!existsSync(file)) return {}
  const module = await import(/* @vite-ignore */ pathToFileURL(file).href)
  return module.OWN_SETTINGS ?? {}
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
      const ownSettings = await ownSettingsAt(join(dir, '..', '..'))
      const { problems, code } = await featureIconsSource(dir, { fresh: serving, ownSettings })
      if (problems.length) {
        const message = `Feature folders need fixing:\n${problems.join('\n')}`
        // A build stops; the dev server keeps going without the broken view
        // or tabs, and the console says which one it left out.
        if (!serving) this.error(message)
        this.warn(message)
      }
      return code
    },
    configureServer(server) {
      const touched = (file) => {
        const parts = relative(dir, file).split(sep)
        if (parts.length !== 2 || parts[0].startsWith('.') || !['manifest.js', 'settings.js', 'plugin.js'].includes(parts[1])) return
        const graph = server.environments?.client?.moduleGraph ?? server.moduleGraph
        const module = graph?.getModuleById(RESOLVED)
        if (module) graph.invalidateModule(module)
        server.ws.send({ type: 'full-reload' })
      }
      for (const event of ['add', 'change', 'unlink']) server.watcher.on(event, touched)
    },
  }
}

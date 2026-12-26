// The feature folders as Node reads them: by listing src/features/. The
// tests, scripts/smoke.mjs and the Vite plugin (vite.features.js) use this,
// because import.meta.glob exists only inside Vite; the bundle gets the same
// list from manifests.vite.js. package.json "imports" serves this file as
// #feature-manifests everywhere but the browser build.

import { existsSync, readdirSync, statSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { pathToFileURL, fileURLToPath } from 'node:url'

export const FEATURES_DIR = fileURLToPath(new URL('./', import.meta.url))

// One file of a feature folder, imported: { module } or { error }, or {}
// when the file is not there. `fresh` reloads a file a long-lived process has
// imported before (the dev server, after an edit).
async function load(file, fresh) {
  if (!existsSync(file)) return {}
  const url = pathToFileURL(file)
  if (fresh) url.search = `?v=${statSync(file).mtimeMs}`
  try {
    // A path known only at run time, read by Node (or Vite's SSR runner) as is.
    return { module: await import(/* @vite-ignore */ url.href) }
  } catch (error) {
    return { error: String(error?.message ?? error) }
  }
}

// Every folder under `dir` as { folder, hasManifest, manifest, hasView,
// error } for its view (docs/feature-views.md) and { hasSettings, settings,
// hasSettingsView, settingsError } for its settings (docs/feature-settings.md),
// and { hasPlugin, plugin, hasPluginView, pluginError } for a built-in plugin
// (docs/plugins/built-in.md).
// A folder missing a file still answers, so the registries can say what it is
// missing instead of skipping it.
export async function readFeatureFolders(dir = FEATURES_DIR, { fresh = false } = {}) {
  if (!existsSync(dir)) return []
  const folders = readdirSync(dir)
    .filter((name) => !name.startsWith('.') && statSync(join(dir, name)).isDirectory())
    .sort()
  return Promise.all(folders.map(async (folder) => {
    const at = (name) => join(dir, folder, name)
    const view = await load(at('manifest.js'), fresh)
    const settings = await load(at('settings.js'), fresh)
    const plugin = await load(at('plugin.js'), fresh)
    return {
      folder,
      hasManifest: existsSync(at('manifest.js')),
      manifest: view.module?.default,
      hasView: existsSync(at('View.jsx')),
      ...(view.error ? { error: view.error } : {}),
      hasSettings: existsSync(at('settings.js')),
      settings: settings.module ? { ...settings.module } : undefined,
      hasSettingsView: existsSync(at('Settings.jsx')),
      ...(settings.error ? { settingsError: settings.error } : {}),
      hasPlugin: existsSync(at('plugin.js')),
      plugin: plugin.module?.default,
      hasPluginView: existsSync(at('Plugin.jsx')),
      ...(plugin.error ? { pluginError: plugin.error } : {}),
    }
  }))
}

// The folder this process reads. RMA_FEATURES_DIR points it at another one,
// which is how the tests prove the console's lists pick up a fixture folder.
const dir = process.env.RMA_FEATURES_DIR ? resolve(process.env.RMA_FEATURES_DIR) : FEATURES_DIR

export const FEATURE_ENTRIES = await readFeatureFolders(dir)

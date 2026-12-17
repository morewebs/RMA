// The feature manifests as Node reads them: by listing src/features/. The
// tests, scripts/smoke.mjs and the Vite plugin (vite.features.js) use this,
// because import.meta.glob exists only inside Vite; the bundle gets the same
// list from manifests.vite.js. package.json "imports" serves this file as
// #feature-manifests everywhere but the browser build.

import { existsSync, readdirSync, statSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'

export const FEATURES_DIR = fileURLToPath(new URL('./', import.meta.url))

// Every folder under `dir` as { folder, manifest, hasView }. A folder with no
// manifest.js still answers (with `manifest: undefined`), so the registry can
// say what it is missing instead of skipping it. `fresh` reloads manifests a
// long-lived process has imported before (the dev server, after an edit).
export async function readFeatureFolders(dir = FEATURES_DIR, { fresh = false } = {}) {
  if (!existsSync(dir)) return []
  const folders = readdirSync(dir)
    .filter((name) => !name.startsWith('.') && statSync(join(dir, name)).isDirectory())
    .sort()
  return Promise.all(folders.map(async (folder) => {
    const file = join(dir, folder, 'manifest.js')
    const hasView = existsSync(join(dir, folder, 'View.jsx'))
    if (!existsSync(file)) return { folder, manifest: undefined, hasView }
    const url = pathToFileURL(file)
    if (fresh) url.search = `?v=${statSync(file).mtimeMs}`
    try {
      // A path known only at run time, read by Node (or Vite's SSR runner) as is.
      const module = await import(/* @vite-ignore */ url.href)
      return { folder, manifest: module.default, hasView }
    } catch (error) {
      return { folder, manifest: undefined, hasView, error: String(error?.message ?? error) }
    }
  }))
}

// The folder this process reads. RMA_FEATURES_DIR points it at another one,
// which is how the tests prove the console's lists pick up a fixture view.
const dir = process.env.RMA_FEATURES_DIR ? resolve(process.env.RMA_FEATURES_DIR) : FEATURES_DIR

export const FEATURE_ENTRIES = await readFeatureFolders(dir)

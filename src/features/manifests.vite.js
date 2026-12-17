// The feature folders as the bundle sees them: Vite inlines every
// src/features/<id>/manifest.js and settings.js here at build time. Node reads
// the folder instead (manifests.node.js); package.json "imports" serves this
// file as #feature-manifests in the browser build only.

const manifests = import.meta.glob('./*/manifest.js', { eager: true, import: 'default' })
const settings = import.meta.glob('./*/settings.js', { eager: true })

const folderOf = (path) => path.split('/')[1]
const folders = [...new Set([...Object.keys(manifests), ...Object.keys(settings)].map(folderOf))]

// The bundle cannot tell whether View.jsx or Settings.jsx is there, and
// leaves hasView and hasSettingsView out; the tests read the folder and do.
export const FEATURE_ENTRIES = folders.map((folder) => {
  const manifest = manifests[`./${folder}/manifest.js`]
  const own = settings[`./${folder}/settings.js`]
  return {
    folder,
    hasManifest: manifest !== undefined,
    manifest,
    hasSettings: own !== undefined,
    settings: own ? { ...own } : undefined,
  }
})

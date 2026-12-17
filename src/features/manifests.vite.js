// The feature manifests as the bundle sees them: Vite inlines every
// src/features/<id>/manifest.js here at build time. Node reads the folder
// instead (manifests.node.js); package.json "imports" serves this file as
// #feature-manifests in the browser build only.

const manifests = import.meta.glob('./*/manifest.js', { eager: true, import: 'default' })

export const FEATURE_ENTRIES = Object.entries(manifests).map(([path, manifest]) => ({
  folder: path.split('/')[1],
  manifest,
}))

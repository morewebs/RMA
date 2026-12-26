// The built-in plugins this build carries (built-in-registry.js) and whether
// each is on (built-in-store.js). Plain modules ask featureOn(id) as they
// build a list; a component also follows builtInStore, or reads `builtIns`
// from usePlugins(), so it draws again when a switch moves.

import { FEATURE_ENTRIES } from '#feature-manifests'
import { buildPluginRegistry } from './built-in-registry.js'
import { createBuiltInStore } from './built-in-store.js'

export const BUILT_IN = buildPluginRegistry(FEATURE_ENTRIES)
if (BUILT_IN.problems.length) {
  console.error(`[openremote] built-in plugins left out:\n${BUILT_IN.problems.join('\n')}`)
}

const win = typeof window === 'undefined' ? null : window
const storage = (() => {
  try {
    return win?.localStorage ?? null
  } catch {
    return null
  }
})()

export const builtInStore = createBuiltInStore({ registry: BUILT_IN, storage, events: win })

/** Whether a feature folder is on. One that is no plugin always is. */
export const featureOn = (id) => builtInStore.read()[id] ?? true

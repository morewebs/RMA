// The feature views this build carries (see registry.js), for the console's
// plain modules and for Node alike: #feature-manifests is the bundle's glob
// in the browser and a listing of the folder everywhere else.

import { FEATURE_ENTRIES } from '#feature-manifests'
import { buildFeatureRegistry } from './registry.js'

export const FEATURES = buildFeatureRegistry(FEATURE_ENTRIES)

// A manifest that fails its checks is left out rather than taking the console
// down with it. The tests and the build refuse to ship one, so this line only
// ever speaks while a feature is being written.
if (FEATURES.problems.length) {
  console.error(`[openremote] feature views left out:\n${FEATURES.problems.join('\n')}`)
}

export const featureById = (id) => FEATURES.byId.get(id) ?? null
export const isFeatureView = (id) => FEATURES.byId.has(id)

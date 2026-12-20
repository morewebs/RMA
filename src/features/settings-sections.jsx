// The React half of the feature settings registry (settings-registry.js
// holds the data, settings-search.js joins it): each feature tab's component
// from its folder's Settings.jsx, and the glyph of each group a feature adds.
// SettingsView draws every tab inside its own section wrapper.
//
// Settings.jsx is read eagerly, not when the tab first opens: a search result
// lands on a row by its data-stg attribute the moment the tab shows, so the
// row has to be on the page already.

import { GearSix } from '@phosphor-icons/react'
import * as GLYPHS from 'virtual:feature-icons'
import ComponentBoundary from '../ComponentBoundary.jsx'
import { FEATURE_SETTINGS } from '../settings-search.js'

const modules = import.meta.glob('./*/Settings.jsx', { eager: true, import: 'default' })

const componentFor = (id) => {
  const folder = FEATURE_SETTINGS.owners.get(id)
  return folder ? modules[`./${folder}/Settings.jsx`]?.[id] ?? null : null
}

// A tab whose Settings.jsx draws nothing for it still opens, and says so;
// the tests read every Settings.jsx for its tabs, so this only speaks while
// one is being written.
const missing = FEATURE_SETTINGS.sections.filter((s) => !componentFor(s.id)).map((s) => s.id)
if (missing.length) {
  console.error(`[openremote] feature settings tabs with nothing to draw: ${missing.join(', ')}`)
}

// The glyph for each group a feature adds, by group id (CATEGORY_ICONS).
export const FEATURE_CATEGORY_ICONS = Object.freeze(Object.fromEntries(
  Object.entries(FEATURE_SETTINGS.icons).map(([id, name]) => [id, GLYPHS[name] ?? GearSix]),
))

// One feature tab's body, below the header (and the Machine picker, for a
// tab marked `machine`). `web` says the web console draws it.
export function FeatureSettingsSection({ id, label, web = false }) {
  const Section = componentFor(id)
  if (!Section) return <p className="stg-lead">This tab is not part of this build.</p>
  return (
    <ComponentBoundary label={label}>
      <Section web={web} />
    </ComponentBoundary>
  )
}

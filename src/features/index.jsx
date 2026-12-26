// The React half of the feature views registry (registry.js holds the data):
// each view's component, loaded the first time it opens, its Phosphor glyph,
// and the keyboard wire for the views whose manifest carries a shortcut.
//
// A manifest names its icon as a string so it stays plain data. The
// virtual:feature-icons module (vite.features.js) turns those names into
// named imports, so the bundle carries only the glyphs the views use.

import { Suspense, lazy } from 'react'
import * as GLYPHS from 'virtual:feature-icons'
import LoadingIndicator from '../LoadingIndicator.jsx'
import { useShortcut } from '../keyboard.jsx'
import { useBuiltInSwitches } from './built-in-host.jsx'
import { FEATURES, featureById } from './views.js'

export { FEATURES, featureById, isFeatureView } from './views.js'

const loaders = import.meta.glob('./*/View.jsx')
const VIEWS = new Map(
  FEATURES.features
    .filter(({ id }) => loaders[`./${id}/View.jsx`])
    .map(({ id }) => [id, lazy(loaders[`./${id}/View.jsx`])]),
)

// Each feature view's glyph, by view id: the sidebar tiles and the palette
// read this beside their own maps.
export const FEATURE_ICONS = Object.freeze(Object.fromEntries(
  FEATURES.features.filter((f) => GLYPHS[f.icon]).map((f) => [f.id, GLYPHS[f.icon]]),
))

// One feature view, with the handles every built-in view is handed:
//   web, paired    which console draws it (desktop and phones: both false)
//   popup          drawn in the window over the app, which onClose closes
//   searchTarget   { view, record } when the palette opened one of its records
//   onOpenView(id), onOpenChat(id), onStartChat(prompt, options)
export function FeatureView({ id, ...props }) {
  const switches = useBuiltInSwitches()
  const View = VIEWS.get(id)
  // A link kept from before its plugin was turned off.
  if (switches[id] === false) return <div className="cv-none">{featureById(id).label} is turned off. Turn it on in Skills &amp; Plugins, under Installed.</div>
  if (!View) return <div className="cv-none">This view is not part of this build.</div>
  return (
    <Suspense
      fallback={<div className="cv-none"><LoadingIndicator label={`Opening ${featureById(id)?.label ?? 'the view'}`} skeleton /></div>}
    >
      <View {...props} />
    </Suspense>
  )
}

function FeatureShortcut({ id, onOpen, enabled }) {
  useShortcut(`view-${id}`, () => onOpen(id), enabled)
  return null
}

// The keyboard wire for every feature view with a shortcut. The web console
// passes `web` and wires only the views it routes.
export function FeatureShortcuts({ onOpen, enabled, web = false }) {
  const switches = useBuiltInSwitches()
  return FEATURES.features
    .filter((f) => f.shortcut && (!web || f.web) && switches[f.id] !== false)
    .map((f) => <FeatureShortcut key={f.id} id={f.id} onOpen={onOpen} enabled={enabled} />)
}

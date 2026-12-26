// The React half of the built-in plugins (built-in-registry.js holds the
// data, built-in-store.js the switches). A feature's Plugin.jsx may hold what
// needs code, each part optional:
//
//   Background   a component mounted once per window for as long as it is on
//   Indicator    a small button in the desktop title bar while something of the
//                plugin runs; it gets onOpen and draws nothing otherwise
//   ending()     what turning it off now would end, or null: { title, body,
//                action }, which the person confirms first
//   off()        end it: it settles once nothing of the plugin runs any more
//
// PluginProvider (src/plugins-host.jsx) mounts the backgrounds and hands the
// list to the console.

import { useSyncExternalStore } from 'react'
import { PuzzlePiece } from '@phosphor-icons/react'
import * as GLYPHS from 'virtual:feature-icons'
import ComponentBoundary from '../ComponentBoundary.jsx'
import { hasTauri, isMobile } from '../platform.js'
import { openPopup } from '../popups.js'
import { FEATURE_SETTINGS } from '../settings-search.js'
import { toastStore } from '../toasts.js'
import { BUILT_IN, builtInStore } from './built-in.js'

const parts = import.meta.glob('./*/Plugin.jsx', { eager: true, import: 'default' })
const partsOf = (id) => parts[`./${id}/Plugin.jsx`] ?? {}

const web = Boolean(globalThis.__OPENREMOTE_WEB__)
const desktopApp = hasTauri && !isMobile && !web

// The ones this console can run. A `desktop` one is the desktop app's alone.
const HERE = BUILT_IN.plugins.filter((plugin) => !plugin.desktop || desktopApp)
const HERE_IDS = new Set(HERE.map(({ id }) => id))

const useSwitches = () => useSyncExternalStore(builtInStore.subscribe, builtInStore.read, builtInStore.read)

/** The built-in plugins of this console: { id, name, description, Icon, enabled, section }. */
export function builtInPlugins(switches) {
  return HERE.map(({ id, name, description, icon }) => ({
    id,
    name,
    description,
    Icon: GLYPHS[icon] ?? PuzzlePiece,
    enabled: switches[id],
    // Its first Settings tab, where the row's Settings button leads.
    section: FEATURE_SETTINGS.sections.find((section) => FEATURE_SETTINGS.owners.get(section.id) === id)?.id ?? null,
  }))
}

/** Which switches are on, drawn again when one moves. */
export { useSwitches as useBuiltInSwitches }

/** Tests of a notification kind and of a sound: false for one whose plugin is off or not here. */
export function useBuiltInOwned() {
  const switches = useSwitches()
  const shown = (owner) => owner === undefined || (HERE_IDS.has(owner) && switches[owner])
  return {
    kindShown: (id) => shown(BUILT_IN.kinds.get(id)),
    cueShown: (name) => shown(BUILT_IN.cues.get(name)),
  }
}

/** What turning it off now would end, for the person to confirm, or null. */
export const builtInEnding = async (id) => (await partsOf(id).ending?.()) ?? null

/** Turns one on or off. Off is kept only once everything it ran has ended. */
export async function setBuiltIn(id, on) {
  if (!on) await partsOf(id).off?.()
  if (!builtInStore.set(id, on)) throw new Error('This setting could not be saved.')
  if (!on) {
    const { kinds } = BUILT_IN.byId.get(id)
    toastStore.clear((toast) => toast.source === 'notify' && kinds.includes(toast.kind))
  }
}

export function BuiltInBackgrounds() {
  const switches = useSwitches()
  return HERE.filter(({ id }) => switches[id] && partsOf(id).Background).map(({ id, name }) => {
    const { Background } = partsOf(id)
    return <ComponentBoundary key={id} label={name} fallback={null}><Background /></ComponentBoundary>
  })
}

/** What runs now, for the title bar. Each opens its plugin's Settings tab. */
export function BuiltInIndicators() {
  const switches = useSwitches()
  return builtInPlugins(switches).filter(({ id, enabled }) => enabled && partsOf(id).Indicator).map(({ id, name, section }) => {
    const { Indicator } = partsOf(id)
    return <ComponentBoundary key={id} label={name} fallback={null}><Indicator onOpen={() => openPopup('settings', { section })} /></ComponentBoundary>
  })
}

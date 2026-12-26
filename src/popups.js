// The views that open over the app instead of in a pane: Settings,
// Metrics and Mobile, plus any feature view whose manifest says `popup`.
// Anything can ask for one (the sidebar, a shortcut, the palette, the
// browser's openremote://settings); the app shows it.

import { FEATURES } from './features/views.js'
import { settingTarget } from './settings-search.js'

export const POPUP_VIEWS = ['settings', 'metrics', 'mobile', ...FEATURES.popupIds]

/** Whether a view of this name opens over the app instead of taking a pane. */
export const opensPopup = (name) => POPUP_VIEWS.includes(name) || name === 'account'

/**
 * What a request to open `name` opens now. Account is a page of Settings, and
 * a setting that lives on another screen opens that screen at the setting.
 */
export function popupFor(name, options = {}) {
  if (name === 'account') return { name: 'settings', options: { section: 'cloud' } }
  const target = name === 'settings' ? settingTarget(options) : null
  if (target?.view) return { name: target.view, options: { key: target.key } }
  return { name, options }
}

const listeners = new Set()

export function openPopup(name, options = {}) {
  for (const fn of listeners) fn(name, options)
}

export function onPopup(fn) {
  listeners.add(fn)
  return () => listeners.delete(fn)
}

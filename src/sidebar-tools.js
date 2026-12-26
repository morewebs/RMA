import { featureOn } from './features/built-in.js'
import { FEATURES, featureById } from './features/views.js'

// Feature views join the group their manifest names (src/features/<id>/).
export const SIDEBAR_TOOL_GROUPS = [
  {
    label: 'Work',
    items: [
      { id: 'board', label: 'Board' },
      { id: 'feed', label: 'Activity feed' },
      { id: 'issues', label: 'Issues & pull requests' },
      ...FEATURES.groups.Work,
    ],
  },
  {
    label: 'Setup',
    items: [
      { id: 'automations', label: 'Automations' },
      { id: 'skills', label: 'Skills' },
      { id: 'plugins', label: 'Plugins' },
      ...FEATURES.groups.Setup,
    ],
  },
]

export function isSidebarTool(view) {
  return SIDEBAR_TOOL_GROUPS.some(({ items }) => items.some(({ id }) => id === view))
}

// Search keeps the two deep links. The sidebar has a single library shortcut.
export const SHORTCUTS = {
  board: 'Board',
  bots: 'Bots',
  skills: 'Skills & Plugins',
  machines: 'Machines',
  feed: 'Activity feed',
  automations: 'Automations',
  issues: 'Issues & pull requests',
  browser: 'Browser',
  // Feature views whose manifest says `tile`: offered, never on by default.
  ...FEATURES.tiles,
}
export const DEFAULT_SHORTCUTS = ['board', 'bots', 'skills', 'machines']

export function sidebarShortcuts(value) {
  if (!Array.isArray(value)) return DEFAULT_SHORTCUTS
  return [...new Set(value.filter(id => typeof id === 'string' && Object.hasOwn(SHORTCUTS, id)))]
}

// Bots stays beside New chat while the other tools scroll away with the list.
const FIXED = new Set(['bots'])

/** The tools above the list, and those that scroll with it, each in the order chosen. */
export function splitShortcuts(tools) {
  return { fixed: tools.filter(id => FIXED.has(id)), scrolling: tools.filter(id => !FIXED.has(id)) }
}

// Where the shortcuts that belong to no search group stand in More.
const MORE = {
  Work: { before: ['bots'], after: ['browser'] },
  Setup: { before: [], after: ['machines'] },
}

/**
 * What More offers: every destination without a row of its own (`shown`), in
 * the groups search uses. `pins` marks one the sidebar can keep, which is one
 * not chosen already (`tools`): Machines is chosen in Local too, and has a row
 * only in Cloud. Plugins shares the row of Skills. `offered` says whether this
 * console can open one at all.
 */
export function moreTools({ shown = [], tools = [], offered = () => true } = {}) {
  return SIDEBAR_TOOL_GROUPS.map(({ label, items }) => {
    const place = MORE[label] ?? { before: [], after: [] }
    const names = Object.fromEntries(items.map(item => [item.id, item.label]))
    return {
      label,
      items: [...new Set([...place.before, ...items.map(({ id }) => id), ...place.after])]
        .filter(id => id !== 'plugins' && !shown.includes(id) && offered(id))
        .map(id => ({
          id, label: SHORTCUTS[id] ?? names[id], pins: Object.hasOwn(SHORTCUTS, id) && !tools.includes(id),
        })),
    }
  }).filter(({ items }) => items.length > 0)
}

// The web console routes only the feature views whose manifest says `web`,
// so it never offers or draws a tile for one it could not open. A view whose
// built-in plugin is off has no tile either, and keeps its place for later.
export function shortcutShown(id, { web = false } = {}) {
  const feature = featureById(id)
  return !feature || (featureOn(id) && (!web || feature.web))
}

export function moveSidebarShortcut(order, movable, id, target) {
  const from = movable.indexOf(id)
  const to = movable.indexOf(target)
  if (from < 0 || to < 0 || from === to) return order

  const next = [...movable]
  next.splice(from, 1)
  next.splice(to, 0, id)
  let index = 0
  return order.map(tool => movable.includes(tool) ? next[index++] : tool)
}

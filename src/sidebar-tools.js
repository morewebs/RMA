import { featureOn } from './features/built-in.js'
import { FEATURES, featureById } from './features/views.js'
import { currentView } from './moved-views.js'

// Feature views join the group their manifest names (src/features/<id>/).
export const SIDEBAR_TOOL_GROUPS = [
  {
    label: 'Work',
    items: [
      { id: 'board', label: 'Board' },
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
  automations: 'Automations',
  issues: 'Issues & pull requests',
  browser: 'Browser',
  // Feature views whose manifest says `tile`: offered, never on by default.
  ...FEATURES.tiles,
}
export const DEFAULT_SHORTCUTS = ['bots', 'board', 'automations', 'skills', 'machines']
// Stored beside a chosen list. A list without it was chosen while Automations
// was off by default, so its absence there says nothing about Automations.
export const SHORTCUTS_VERSION = 2

export function sidebarShortcuts(value, version = SHORTCUTS_VERSION) {
  if (!Array.isArray(value)) return DEFAULT_SHORTCUTS
  const list = [...new Set(value.map(currentView).filter(id => typeof id === 'string' && Object.hasOwn(SHORTCUTS, id)))]
  // An empty sidebar was asked for, and stays empty.
  if (version >= SHORTCUTS_VERSION || !list.length || list.includes('automations')) return list
  const board = list.indexOf('board')
  list.splice(board < 0 ? list.length : board + 1, 0, 'automations')
  return list
}

// Bots stays beside New chat while the other tools scroll away with the list.
const FIXED = new Set(['bots'])

/** The tools above the list, and those that scroll with it, each in the order chosen. */
export function splitShortcuts(tools) {
  return { fixed: tools.filter(id => FIXED.has(id)), scrolling: tools.filter(id => !FIXED.has(id)) }
}

// Where the shortcuts that belong to no search group stand in More.
const MORE = { Work: { before: ['bots'], after: ['browser'] } }
// These have a row or none: Settings is where a hidden one comes back.
// Plugins shares the row of Skills.
const NEVER_IN_MORE = new Set(['automations', 'machines', 'plugins'])

/**
 * What More offers: the other destinations without a row of their own
 * (`shown`), in the groups search uses. `offered` says whether this console
 * can open one at all.
 */
export function moreTools({ shown = [], offered = () => true } = {}) {
  return SIDEBAR_TOOL_GROUPS.map(({ label, items }) => {
    const place = MORE[label] ?? { before: [], after: [] }
    const names = Object.fromEntries(items.map(item => [item.id, item.label]))
    return {
      label,
      items: [...new Set([...place.before, ...items.map(({ id }) => id), ...place.after])]
        .filter(id => !NEVER_IN_MORE.has(id) && !shown.includes(id) && offered(id))
        .map(id => ({ id, label: SHORTCUTS[id] ?? names[id] })),
    }
  }).filter(({ items }) => items.length > 0)
}

/**
 * A menu of one is a detour: the last place without a row stands where More
 * would, and there is no More.
 */
export function withLoneTool(tools, more) {
  const left = more.flatMap(({ items }) => items)
  return left.length === 1 ? { tools: [...tools, left[0].id], more: [] } : { tools, more }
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

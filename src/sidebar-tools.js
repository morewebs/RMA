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

// The web console routes only the feature views whose manifest says `web`,
// so it never offers or draws a tile for one it could not open.
export function shortcutShown(id, { web = false } = {}) {
  const feature = featureById(id)
  return !feature || !web || feature.web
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

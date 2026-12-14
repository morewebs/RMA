export const SIDEBAR_TOOL_GROUPS = [
  {
    label: 'Work',
    items: [
      { id: 'board', label: 'Board' },
      { id: 'feed', label: 'Activity feed' },
      { id: 'issues', label: 'Issues & pull requests' },
    ],
  },
  {
    label: 'Setup',
    items: [
      { id: 'automations', label: 'Automations' },
      { id: 'skills', label: 'Skills' },
      { id: 'plugins', label: 'Plugins' },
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
}
export const DEFAULT_SHORTCUTS = ['board', 'bots', 'skills', 'machines']

export function sidebarShortcuts(value) {
  if (!Array.isArray(value)) return DEFAULT_SHORTCUTS
  return [...new Set(value.filter(id => typeof id === 'string' && Object.hasOwn(SHORTCUTS, id)))]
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

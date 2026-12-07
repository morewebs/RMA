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

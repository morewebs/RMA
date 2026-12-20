import { dynamicEntries, SETTINGS_ENTRIES, visibleSections } from '../settings-search.js'
import { text } from '../shape.js'

export const accountSettings = [
  { id: 'workspace-general', label: 'Account', detail: 'Sign-in, updates and account policies', terms: ['email', 'sign out', 'legal', 'privacy policy', 'auto update'] },
  { id: 'workspace-devices', label: 'Devices', detail: 'Machines and other signed-in devices', terms: ['link', 'computer', 'browser', 'online', 'remove', 'pair'] },
  { id: 'workspace-security', label: 'Privacy & access', detail: 'Connection mode and data access', terms: ['security', 'encryption', 'cloud features', 'hosted'] },
  { id: 'workspace-integrations', label: 'Cloud MCP', detail: 'Manage hosted endpoints and their permissions', terms: ['integration', 'endpoint', 'tools', 'claude', 'gemini'] },
]

const workspaceIds = ['appearance', 'new-tasks', 'confirmations', 'archived', 'keyboard']

export function workspaceSettingGroups(mobile = false) {
  const available = visibleSections(mobile, { web: true }).filter(({ id }) => id !== 'cloud')
  return [
    { id: 'cloud', label: 'Cloud', sections: accountSettings },
    { id: 'workspace', label: 'Workspace', sections: workspaceIds.flatMap(id => available.filter(section => section.id === id)) },
    { id: 'advanced', label: 'Advanced', sections: available.filter(section => !workspaceIds.includes(section.id)) },
  ]
}

export function workspaceSettingTarget(target, available) {
  if (target?.section === 'cloud') return { ...target, section: 'workspace-general' }
  if (available.some(({ id }) => id === target?.section)) return target
  return { section: 'workspace-general' }
}

export function workspaceSettingIndex(data, mobile = false) {
  const sections = new Set(visibleSections(mobile, { web: true }).map(({ id }) => id))
  return [
    ...accountSettings.map(({ id, detail, label, terms }) => ({ section: id, key: id, detail, label, terms })),
    { section: 'workspace-general', key: 'workspace-updates', label: 'Update linked apps automatically', detail: 'Keep coding apps up to date.', terms: ['auto update'] },
    ...[...SETTINGS_ENTRIES, ...dynamicEntries(data)]
      .filter(({ section, key }) => sections.has(section) && key !== 'cloud' && !key.startsWith('keyboard-browser-'))
      .map(entry => entry.section === 'cloud' ? { ...entry, section: 'workspace-general' } : entry),
  ]
}

export function linkedDeviceGroups(devices, thisDevice) {
  const rows = (Array.isArray(devices) ? devices : []).filter(device => typeof device?.id === 'string' && device.id)
  const isBrowser = device => device.kind === 'web' || device.platform === 'web'
  const machine = rows.filter(device => device.kind === 'machine')
  const currentBrowser = rows.find(device => device.id === thisDevice && isBrowser(device)) ?? null
  const other = rows.filter(device => device.kind !== 'machine' && !isBrowser(device))
  const browsers = rows.filter(device => isBrowser(device) && device.kind !== 'machine' && device !== currentBrowser)
  for (const group of [machine, other, browsers]) {
    group.sort((a, b) => Number(Boolean(b.online)) - Number(Boolean(a.online)) || text(a.name).localeCompare(text(b.name)))
  }
  return { machine, currentBrowser, other, browsers }
}

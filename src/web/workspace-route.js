// A browser URL selects a workspace, not a peer permission or an API target.
const machineId = /^[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}$/i
const views = new Set(['devices', 'teams', 'settings', 'security', 'integrations'])
const workspaceId = (id) => id && machineId.test(id) && id !== '00000000-0000-0000-0000-000000000000' ? id.toLowerCase() : null

export function workspaceRoute(search = '') {
  const params = new URLSearchParams(search)
  const id = params.get('device')
  const view = params.get('view')
  return {
    device: workspaceId(id),
    view: views.has(view) ? view : null,
    ...(view === 'teams' && workspaceId(params.get('team')) ? { team: workspaceId(params.get('team')) } : {}),
  }
}

export function workspaceSearch(search, route) {
  const params = new URLSearchParams(search)
  for (const key of ['code', 'state', 'error', 'error_description', 'device', 'view', 'team']) params.delete(key)
  if (route.device) params.set('device', route.device)
  if (route.view) params.set('view', route.view)
  if (route.view === 'teams' && route.team) params.set('team', route.team)
  return params.size ? '?' + params : ''
}

export function workspaceMachine(devices, id) {
  return id ? devices.find((device) => device?.kind === 'machine' && device.id === id) ?? null : null
}

export function workspaceSummaries(rows, device) {
  return device ? rows.filter((row) => row.executor === device) : rows
}

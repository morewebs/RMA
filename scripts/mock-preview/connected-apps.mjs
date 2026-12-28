// Apps that use RMA through rma-mcp, for the preview: two that were answered
// and, when asked for, one that waits. Changed by the same routes the page calls.

const MINUTE = 60_000
const PERMISSIONS = [
  ['machines:read', 'See your computers, Apps and projects'],
  ['chats:read', 'Read your chats'],
  ['chats:create', 'Start chats'],
  ['chats:prompt', 'Send messages to chats'],
  ['chats:control', 'Stop, change and delete chats'],
  ['chats:permissions', 'Choose how much chats may do without asking'],
  ['approvals:answer', 'Answer permission requests and questions for you'],
  ['cli:read', 'See everything else in RMA'],
  ['cli:write', 'Change everything else in RMA, such as bots and automations'],
  ['cli:control', 'Manage RMA itself, such as plugins and sign-ins'],
].map(([id, label]) => ({ id, label }))
const ids = PERMISSIONS.map(({ id }) => id)
const refusal = (status, code, error) => ({ status, body: { error, code } })

export function createConnectedAppsMock() {
  let apps = []
  return {
    reset(waiting = false) {
      const now = Date.now()
      const app = (id, name, state, asked, granted, ago) => ({ id, name, state, asked, granted, first_seen: now - 40 * 60 * MINUTE, last_seen: now - ago * MINUTE })
      apps = [
        ...(waiting ? [app('app-cursor', 'Cursor', 'waiting', ids.slice(0, 6), [], 1)] : []),
        app('app-claude', 'Claude Code', 'allowed', ids, ids.filter((id) => id !== 'chats:permissions' && id !== 'approvals:answer'), 12),
        app('app-script', 'nightly-report', 'refused', ids.slice(0, 2), [], 26 * 60),
      ]
    },
    handle(method, path, body) {
      if (path === '/mcp-apps' && method === 'GET') return { status: 200, body: { permissions: PERMISSIONS, apps } }
      const id = /^\/mcp-apps\/([^/]+)$/.exec(path)?.[1]
      if (!id || !['PUT', 'DELETE'].includes(method)) return null
      const app = apps.find((one) => one.id === id)
      if (!app) return refusal(404, 'not_found', 'That app is no longer in the list.')
      if (method === 'DELETE') {
        apps = apps.filter((one) => one !== app)
        return { status: 200, body: {} }
      }
      if (body.state === 'allowed' && !body.granted?.length) return refusal(400, 'nothing_granted', "Turn on at least one permission, or don't allow the app.")
      Object.assign(app, { state: body.state, granted: body.state === 'allowed' ? body.granted : [] })
      return { status: 200, body: app }
    },
  }
}

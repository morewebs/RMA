import { randomUUID } from 'node:crypto'

// Machine MCP for the preview: a computer with two assistants, a command that
// is running and activity to open, changed by the same routes the page calls.

const MINUTE = 60_000
const HOUR = 60 * MINUTE
const HOME = 'C:\\Users\\alex'
const PROJECT = `${HOME}\\Projects\\calendar`

const PARSER_DIFF = `--- a/src/parse-date.js
+++ b/src/parse-date.js
@@ -12,8 +12,11 @@ const ISO = /^(\\d{4})-(\\d{2})-(\\d{2})$/
 export function parseDate(text) {
   const match = ISO.exec(text)
   if (!match) return null
-  const [, year, month, day] = match.map(Number)
-  return new Date(year, month - 1, day)
+  const [year, month, day] = match.slice(1).map(Number)
+  const date = new Date(year, month - 1, day)
+  // February 30 would roll over into March.
+  if (date.getMonth() !== month - 1) return null
+  return date
 }
 
 export function formatDate(date) {
@@ -41,4 +44,4 @@ export function formatRange(from, to) {
   const start = formatDate(from)
   const end = formatDate(to)
-  return start === end ? start : start + ' to ' + end
+  return start === end ? start : \`\${start} to \${end}\`
 }
`

const TEST_DIFF = `--- /dev/null
+++ b/test/parse-date.test.js
@@ -0,0 +1,8 @@
+import assert from 'node:assert/strict'
+import test from 'node:test'
+import { parseDate } from '../src/parse-date.js'
+
+test('impossible dates are refused', () => {
+  assert.equal(parseDate('2026-02-30'), null)
+  assert.equal(parseDate('2026-04-31'), null)
+})
`

const TEST_OUTPUT = `> calendar@2.4.0 test
> node --test

✔ impossible dates are refused (1.2ms)
✔ leap years keep February 29 (0.3ms)
✔ ranges that start and end on one day print once (0.2ms)
ℹ tests 3
ℹ pass 3
ℹ fail 0
ℹ duration_ms 84.1
`

export const MACHINE_MCP_STATES = ['off', 'e2ee', 'on', 'empty', 'offline', 'agents_error', 'gateway_too_old', 'expired', 'paused', 'gone']

export function createMachineMcpMock() {
  let state, mode

  const link = () => {
    const slug = `mcp_${randomUUID().replaceAll('-', '').slice(0, 24)}`
    return { id: randomUUID(), url: `https://api.moreweb.space/v1/openremote/mcp/${slug}` }
  }

  function reset(next = 'off') {
    mode = next
    const now = Date.now()
    const claude = { id: 'agent-claude', name: 'Claude' }
    const chatgpt = { id: 'agent-chatgpt', name: 'ChatGPT' }
    const on = !['off', 'e2ee', 'gateway_too_old'].includes(next)
    const full = on && next !== 'empty'
    state = {
      enabled: on, access: 'full', start_in: null,
      privacy: next === 'e2ee' ? 'e2ee' : 'cloud_features',
      endpoint: on ? { id: 'preview-endpoint', url: 'https://api.moreweb.space/v1/openremote/mcp/mcp_3f9a1c7be2d84056a1b0c9d2' } : null,
      agents: full ? [
        { client_id: 'client-claude', name: 'Claude', first_seen_at: now - 6 * 24 * HOUR, last_seen_at: now - 40_000 },
        { client_id: 'client-chatgpt', name: 'ChatGPT', first_seen_at: now - 26 * HOUR, last_seen_at: now - 3 * HOUR },
      ] : [],
      tasks: full ? [
        { id: 'task-dev', agent_id: claude.id, agent_name: 'Claude', command: 'npm run dev -- --port 4100', cwd: PROJECT, started_at_ms: now - 4 * MINUTE, running: true, exit_code: null },
      ] : [],
      activity: full ? [
        { id: 'a9', at: now - 40_000, agent: claude, tool: 'Read', summary: 'src/parse-date.js', path: `${PROJECT}\\src\\parse-date.js`, status: 'done', duration_ms: 12, undo: 'none' },
        { id: 'a8', at: now - 2 * MINUTE, agent: claude, tool: 'Bash', summary: 'npm test', status: 'done', duration_ms: 2140, exit_code: 0, undo: 'none', output: TEST_OUTPUT },
        { id: 'a7', at: now - 3 * MINUTE, agent: claude, tool: 'Write', summary: 'test/parse-date.test.js', path: `${PROJECT}\\test\\parse-date.test.js`, status: 'done', duration_ms: 9, added: 8, removed: 0, undo: 'available', diff: TEST_DIFF },
        { id: 'a6', at: now - 3.5 * MINUTE, agent: claude, tool: 'Edit', summary: 'src/parse-date.js', path: `${PROJECT}\\src\\parse-date.js`, status: 'done', duration_ms: 14, added: 6, removed: 3, undo: 'available', diff: PARSER_DIFF },
        { id: 'a5', at: now - 4 * MINUTE, agent: claude, tool: 'Bash', summary: 'npm run dev -- --port 4100', status: 'running', task_id: 'task-dev', undo: 'none', output: 'VITE v7.1.0  ready in 412 ms\n\n  Local:   http://localhost:4100/\n' },
        { id: 'a4', at: now - 5 * MINUTE, agent: claude, tool: 'Bash', summary: 'npm test', status: 'done', duration_ms: 1980, exit_code: 1, undo: 'none', output: '✖ impossible dates are refused\n  AssertionError: 2026-03-02 !== null\n' },
        { id: 'a3', at: now - 6 * MINUTE, agent: claude, tool: 'OpenProject', summary: PROJECT, path: PROJECT, status: 'done', duration_ms: 160, undo: 'none' },
        // Changed by hand since, so undoing it is refused.
        { id: 'a2', at: now - 3 * HOUR, agent: chatgpt, tool: 'Edit', summary: 'README.md', path: `${PROJECT}\\README.md`, status: 'done', duration_ms: 11, added: 1, removed: 1, undo: 'available', diff: '--- a/README.md\n+++ b/README.md\n@@ -1,3 +1,3 @@\n # Calendar\n \n-Import dates.\n+Import dates from a spreadsheet.\n', touched: true },
        { id: 'a1', at: now - 26 * HOUR, agent: chatgpt, tool: 'Grep', summary: 'TODO', path: PROJECT, status: 'stopped', duration_ms: 45_000, undo: 'none' },
      ] : [],
    }
  }

  const row = ({ diff: _diff, output: _output, touched: _touched, ...entry }) => entry
  const view = (limit) => ({
    enabled: state.enabled, access: state.access, start_in: state.start_in, default_start_in: HOME,
    computer: 'Preview desktop', shell: 'Git Bash',
    cloud: {
      state: mode === 'offline' ? 'offline' : mode === 'expired' ? 'revoked' : 'online',
      can_manage: mode !== 'expired', ...(mode === 'offline' ? {} : { privacy_mode: state.privacy }),
    },
    ...(state.endpoint ? { endpoint: { ...state.endpoint, ...(['paused', 'gone'].includes(mode) ? { state: mode } : {}) } } : {}),
    agents: ['offline', 'agents_error'].includes(mode) ? [] : state.agents,
    ...(['offline', 'agents_error'].includes(mode) ? { agents_error: 'cloud_unreachable' } : {}),
    tasks: state.tasks.filter(({ running }) => running), activity: state.activity.slice(0, limit).map(row),
  })
  const stop = (task) => {
    task.running = false
    for (const entry of state.activity) {
      if (entry.task_id === task.id) Object.assign(entry, { status: 'stopped', duration_ms: Date.now() - entry.at })
    }
  }

  /** Answers one request as `{body, status}`, or null when the route is not its own. */
  function handle(method, path, query, body) {
    const refuse = (status, code, error) => ({ status, body: { error, code } })
    const now = () => ({ status: 200, body: view(200) })
    const reach = () => mode === 'offline' ? refuse(502, 'cloud_unreachable', 'moreweb could not be reached') : null
    const at = `${method} ${path}`
    if (at === 'GET /machine-mcp') {
      return { status: 200, body: view(Math.min(200, Math.max(1, Number(query.get('activity_limit')) || 50))) }
    }
    if (at === 'POST /machine-mcp/turn-on') {
      if (mode === 'gateway_too_old') return refuse(409, 'gateway_too_old', 'the gateway does not know Machine MCP')
      if (state.privacy === 'e2ee' && !body.allow_cloud_features) return refuse(409, 'cloud_features_required', 'this account allows end-to-end encrypted connections only')
      const refused = reach()
      if (refused) return refused
      state.privacy = 'cloud_features'
      if (mode === 'gone') state.endpoint = null
      if (['paused', 'gone'].includes(mode)) mode = 'on'
      state.endpoint ??= link()
      state.enabled = true
      return now()
    }
    if (at === 'POST /machine-mcp/turn-off') {
      state.enabled = false
      state.tasks.forEach(stop)
      return now()
    }
    if (at === 'PUT /machine-mcp/settings') {
      if ('access' in body && !['read', 'edit', 'full'].includes(body.access)) return refuse(400, 'invalid_access', 'access is read, edit or full')
      if ('access' in body) state.access = body.access
      if ('start_in' in body) state.start_in = body.start_in
      return now()
    }
    if (at === 'POST /machine-mcp/new-link') {
      const refused = reach()
      if (refused) return refused
      state.endpoint = link()
      state.agents = []
      return now()
    }
    if (at === 'POST /machine-mcp/agents/disconnect') {
      const refused = reach()
      if (refused) return refused
      state.agents = state.agents.filter(({ client_id }) => client_id !== body.client_id)
      return now()
    }
    if (at === 'POST /machine-mcp/stop-all') {
      state.tasks.forEach(stop)
      return now()
    }
    const task = path.match(/^\/machine-mcp\/tasks\/([^/]+)\/stop$/)
    if (task && method === 'POST') {
      const found = state.tasks.find(({ id }) => id === decodeURIComponent(task[1]))
      if (!found?.running) return refuse(404, 'not_running', 'That command is no longer running.')
      stop(found)
      return now()
    }
    const entry = path.match(/^\/machine-mcp\/activity\/([^/]+)(\/undo)?$/)
    if (entry && method === (entry[2] ? 'POST' : 'GET')) {
      const found = state.activity.find(({ id }) => id === decodeURIComponent(entry[1]))
      if (!found) return refuse(404, 'not_found', 'That entry is no longer in the list.')
      if (entry[2]) {
        if (found.touched) return refuse(409, 'changed_since', 'the file changed after the edit')
        if (found.undo !== 'available') return refuse(409, 'cannot_undo', 'This cannot be undone here.')
        found.undo = 'undone'
      }
      const { touched: _touched, ...detail } = found
      return { status: 200, body: detail }
    }
    // Preview only: one more thing an assistant did, or one more command.
    if (at === 'POST /__preview/machine-mcp/act') {
      const id = randomUUID()
      state.activity.unshift({ id, at: Date.now(), agent: { id: 'agent-claude', name: 'Claude' }, tool: 'Read', summary: `src/file-${state.activity.length}.js`, status: 'done', duration_ms: 8, undo: 'none' })
      if (body.task) state.tasks.unshift({ id, agent_id: 'agent-claude', agent_name: 'Claude', command: 'npm run build', cwd: PROJECT, started_at_ms: Date.now(), running: true, exit_code: null })
      return now()
    }
    return null
  }

  reset()
  return { handle, reset }
}

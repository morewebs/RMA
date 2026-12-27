import { randomUUID } from 'node:crypto'

const HOUR = 3_600_000
const DAY = 24 * HOUR
// The daemon names a run's chat after its rule and the time it started.
const WHEN = new Intl.DateTimeFormat('en-US', { month: 'short', day: 'numeric', hour: '2-digit', minute: '2-digit', hourCycle: 'h23' })
const runTitle = (name, at) => `${name} - ${WHEN.format(at)}`

/** The rules of the preview: saved, paused, removed and run by hand. A run ends
 *  when its chat does, so answering the chat's question frees its rule. */
export function createMockRules({ startRun, chatOf }) {
  let rules = []
  const settle = () => {
    for (const rule of rules) {
      const run = rule.runs?.[0]
      if (run?.status !== 'running') continue
      const status = chatOf(run.chat)?.status
      if (status === 'starting' || status === 'working' || status === 'running' || status === 'waiting') continue
      Object.assign(run, { status: status === 'failed' ? 'failed' : status === 'idle' ? 'completed' : 'interrupted', finished_at: Date.now() })
    }
    return rules
  }
  return {
    reset(next = []) { rules = next },
    /** The answer to a rules route, or null for a path that is not one. */
    handle(method, path, body) {
      if (path === '/automations' && method === 'GET') return { body: settle() }
      if (path === '/automations' && method === 'POST') {
        const { request_id: _request, ...fields } = body
        const saved = rules.find((rule) => rule.id === fields.id)
        const rule = { created_at: Date.now(), runs: [], ...saved, ...fields, id: saved?.id ?? randomUUID(), enabled: fields.enabled ?? saved?.enabled ?? true }
        rules = saved ? rules.map((row) => row === saved ? rule : row) : [...rules, rule]
        return { body: rule }
      }
      const [, id, action] = path.match(/^\/automations\/([^/]+)(?:\/(enabled|run))?$/) ?? []
      if (!id) return null
      const rule = settle().find((row) => row.id === id)
      if (!rule) return { status: 404, body: { error: 'No such preview rule' } }
      if (method === 'DELETE' && !action) {
        rules = rules.filter((row) => row !== rule)
        return { body: { ok: true } }
      }
      if (method !== 'POST') return null
      if (action === 'enabled') {
        Object.assign(rule, { enabled: body.enabled === true, consecutive_failures: 0 })
        return { body: rule }
      }
      if (action !== 'run') return null
      if (rule.runs[0]?.status === 'running') return { status: 409, body: { error: 'This rule already has a run in progress.' } }
      const at = Date.now()
      const chat = startRun(rule, runTitle(rule.name, at))
      rule.runs = [{ id: randomUUID(), chat: chat.id, status: 'running', started_at: at }, ...rule.runs]
      Object.assign(rule, { last_chat: chat.id, last_run: at })
      const { events: _events, ...row } = chat
      return { body: row }
    },
  }
}

/** What is done at an App's limit. `limitOf` finds a chat, `goOn` lets one go on. */
export function createMockLimits({ chatOf, goOn, changed }) {
  let saved = { rules: [], switches: {} }
  const receipt = (result) => ({ body: { receipt: { id: randomUUID() }, result } })
  const apps = (own) => [
    { id: 'codex', name: 'Codex', left: 59, reset: Date.now() + 3 * DAY, full: false, used: true },
    { id: 'grok', name: 'Grok', left: 0, reset: Date.now() + 5 * HOUR, full: true, used: true },
    { id: 'opencode', name: 'OpenCode', left: null, reset: null, full: false, used: false },
  ].filter((app) => app.id !== own)
  return {
    reset(next = { rules: [], switches: {} }) { saved = next },
    handle(method, path, body) {
      const chat = path.match(/^\/sessions\/([^/]+)\/limit$/)?.[1]
      if (chat) {
        const session = chatOf(chat)
        if (!session) return { status: 404, body: { error: 'No such preview chat' } }
        if (method === 'GET') return { body: { limit: session.limit ?? null, apps: apps(session.harness), always: saved.switches[session.harness] ?? null } }
        if (body.action === 'switch') goOn(session, body.app)
        else changed(session, { ...session.limit, next: body.action === 'later' ? { at: session.limit.reset + 10_000, text: 'continue' } : undefined })
        const { events: _events, ...row } = session
        return receipt(row)
      }
      if (path === '/limits/rules' && method === 'GET') return { body: saved }
      if (path === '/limits/rules/test') return receipt(body.url.includes('down') ? { ok: false, error: 'Nothing answered at this address.' } : { ok: true, status: 200 })
      if (path === '/limits/rules' && method === 'POST') {
        const { request_id: _request, ...fields } = body
        const old = saved.rules.find((rule) => rule.id === fields.id)
        const rule = { runs: [], enabled: true, ...old, ...fields, id: old?.id ?? randomUUID(), name: fields.name || `When ${fields.harness} hits a limit`,
          text: fields.text || 'continue', headers: fields.headers.map((header) => header.name) }
        saved.rules = old ? saved.rules.map((row) => (row === old ? rule : row)) : [...saved.rules, rule]
        return receipt(rule)
      }
      const [, id, enabled] = path.match(/^\/limits\/rules\/([^/]+?)(\/enabled)?$/) ?? []
      if (id && method === 'DELETE') saved.rules = saved.rules.filter((rule) => rule.id !== id)
      else if (id && enabled) saved.rules = saved.rules.map((rule) => (rule.id === id ? { ...rule, enabled: body.enabled } : rule))
      const from = path.match(/^\/limits\/switches\/([^/]+)$/)?.[1]
      if (from) {
        const { [from]: _old, ...others } = saved.switches
        saved.switches = body.to ? { ...others, [from]: body.to } : others
      }
      return id || from ? receipt(saved) : null
    },
  }
}

/** Two chats at a limit, one with a plan, and one automation that has run. */
export function limitsScenario({ session, now }) {
  const stopped = (id, title, app, limit) => ({ ...session(id, title, app, '/preview/rma'), harness_session_ref: id,
    limit: { harness: app, since: now - 60_000, ...limit } })
  return {
    chats: [
      stopped('limit-known', 'Tidy the release notes', 'claude', { reset: now + 2 * HOUR }),
      stopped('limit-planned', 'Check the installer', 'claude', { reset: now + 2 * HOUR, next: { at: now + 2 * HOUR + 10_000, text: 'continue' } }),
      stopped('limit-unknown', 'Port the settings page', 'opencode', {}),
      session('limit-none', 'Explain the failing check', 'codex', '/preview/website'),
    ],
    saved: {
      switches: { grok: 'codex' },
      rules: [{ id: 'limit-rule', name: 'When OpenCode hits a limit', harness: 'opencode', method: 'POST', url: 'http://localhost:3000/limit',
        headers: ['Authorization'], wait_seconds: 15, text: 'continue', enabled: true, runs: [
          { at: now - HOUR, chat: 'limit-unknown', state: 'continued', status: 200 },
          { at: now - 3 * HOUR, chat: 'limit-gone', state: 'failed', status: 503, error: 'The address answered 503.' },
        ] }],
    },
  }
}

/** Rules of every kind of schedule, and runs in every state. The first is from
 *  before a run's chat named its rule. */
export function rulesScenario({ session, now }) {
  const at = (days, hour) => new Date(now - days * DAY).setHours(hour, 0, 0, 0)
  const rule = (id, name, trigger, task, extra) => ({
    id, name, trigger, task, harness: 'claude', workspace: '/preview/website', enabled: true, created_at: now - 30 * DAY, ...extra,
  })
  const run = (chat, started, status, extra) =>
    ({ id: `run-${chat}`, chat, status, started_at: started, ...(status === 'running' ? {} : { finished_at: started + 4 * 60_000 }), ...extra })
  const chat = (id, title, project, extra) =>
    ({ ...session(id, title, 'claude', `/preview/${project}`), started_by: 'automation', ...extra })

  const tests = 'Check failing tests'
  const issues = 'Summarise open issues'
  return {
    chats: [
      { ...chat('run-waiting', runTitle(tests, now - 2 * HOUR), 'website', { rule_id: 'rule-tests' }), asks: 'npm test' },
      chat('run-tests-before', runTitle(tests, at(2, 18)), 'website', { rule_id: 'rule-tests' }),
      chat('run-issues', runTitle(issues, at(6, 9)), 'rma', { rule_id: 'rule-issues', status: 'failed' }),
      chat('run-triage', 'Triage new issues and label the ones that', 'rma', { started_by: undefined }),
    ],
    rules: [
      rule('rule-triage', 'Morning triage', { kind: 'schedule', time: '09:00' }, 'Triage new issues and label the ones that need a reply.', {
        workspace: '/preview/rma', last_chat: 'run-triage', last_run: at(1, 9), runs: [run('run-triage', at(1, 9), 'completed', { cost_usd: 0.42 })],
      }),
      rule('rule-tests', tests, { kind: 'schedule', cron: '0 18 * * 1-5' }, 'Check failing tests in website.', {
        last_chat: 'run-waiting', last_run: now - 2 * HOUR,
        runs: [run('run-waiting', now - 2 * HOUR, 'running'), run('run-tests-before', at(2, 18), 'completed')],
      }),
      rule('rule-issues', issues, { kind: 'schedule', cron: '0 9 * * 1' }, 'Summarise open issues.', {
        workspace: '/preview/rma', last_chat: 'run-issues', last_run: at(6, 9), consecutive_failures: 1,
        runs: [run('run-issues', at(6, 9), 'failed', { error: 'The App stopped before it finished.' })],
      }),
      rule('rule-hook', 'Deploy follow-up', { kind: 'webhook', key: 'preview-key' }, 'Read the deploy log and list what changed.', { enabled: false, runs: [] }),
    ],
  }
}

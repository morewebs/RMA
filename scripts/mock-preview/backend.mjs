import { randomUUID } from 'node:crypto'
import { readFile } from 'node:fs/promises'
import { APP_ACCOUNTS, CHAT_APPS, Refusal, createMockModels } from './models.mjs'
import { createBotFromTemplate } from '../../src/bots.js'
import { addDays, previousWeekStart } from '../../src/recap-summary.js'
import { botsScenario, createMockBots, eventRoutines } from './bots.mjs'
import { GITHUB_PROJECTS, gitAnswer, githubAnswer } from './github.mjs'
import { createConnectedAppsMock } from './connected-apps.mjs'
import { createMockFiles } from './files.mjs'
import { createMockMoves } from './moves.mjs'
import { createMockTerminals } from './terminals.mjs'
import { createMockMachines, MACHINE_PROJECTS } from './machines.mjs'
import { createMachineMcpMock, MACHINE_MCP_STATES } from './machine-mcp.mjs'
import { createSharedChats } from './shared-chats.mjs'
import { createMockLimits, createMockRules, limitsScenario, rulesScenario } from './rules.mjs'
import { sampleCommands } from './commands.mjs'
import { createMockTasks } from './tasks.mjs'
import { createMockReplies } from './replies.mjs'
import { createMockOutside } from './outside.mjs'
import { createMockSearch, searchChats } from './search.mjs'
import { usageAccounts } from './usage.mjs'
import { createMockMedia } from './media.mjs'

// A large team, so the Teams page can be read at the size it is built for.
const FIRST = ['sam', 'jo', 'kim', 'ria', 'noor', 'lee', 'ana', 'ben', 'chen', 'dara', 'eli', 'fay', 'gus', 'hana', 'ivan', 'jules', 'kai', 'lena', 'milo', 'nia']
const LAST = ['rivera', 'park', 'haddad', 'okafor', 'novak', 'silva', 'tanaka', 'berg', 'costa', 'dubois', 'moreau', 'patel', 'quinn', 'reyes', 'lind']
const DAY = 86400
const DEVICE = 'preview-desktop'

function previewCrowd(self, count, invited) {
  const now = Date.now() / 1000
  const members = [{ ...self, role: 'owner', joined_at: now - 420 * DAY }]
  for (let i = 0; i < count; i += 1) {
    const role = i === 0 ? 'owner' : i < 7 ? 'admin' : i % 9 === 0 ? 'viewer' : 'member'
    const email = `${FIRST[i % FIRST.length]}.${LAST[Math.floor(i / FIRST.length) % LAST.length]}@example.test`
    members.push({ account_id: `preview-${i}`, email, role, joined_at: now - (count - i) * DAY * 1.3 })
  }
  const invites = Array.from({ length: invited }, (_, i) => ({
    id: `preview-invite-${i}`, email: `new.hire${i + 1}@example.test`, role: i % 7 === 0 ? 'viewer' : 'member',
    expires_at: now + (1 + (i % 7)) * DAY, invited_by: self.email,
    ...(i % 11 === 3 ? { mail: 'limit', mailed_at: null } : { mail: 'sent', mailed_at: now - (6 - (i % 7)) * DAY - 7200 }),
  }))
  const expired = [{ id: 'preview-expired', email: 'late.reply@example.test', role: 'member', expires_at: now - 3 * DAY, mail: 'sent', mailed_at: now - 10 * DAY }]
  return { members, invites, expired }
}

function previewTeam(id, name, self, myRole, people, extra = {}) {
  const now = Date.now() / 1000
  const members = people.map(([account, email, role], i) => ({ account_id: account, email, role, joined_at: now - (60 - i) * DAY }))
  if (self) members.push({ ...self, role: myRole, joined_at: now - 12 * DAY })
  return { id, name, domain: null, join_role: 'member', members, invites: [], expired: [], link: null, apps: [], ...extra }
}

// Plainly a stand-in: it copies nothing of a provider's page and asks for nothing.
const SIGN_IN_PAGE = `<!doctype html><meta charset="utf-8"><meta name="viewport" content="width=device-width">
<title>Mock sign-in</title>
<style>body{font:16px/1.5 system-ui;max-width:26rem;margin:15vh auto;padding:0 1.5rem;color:#ddd;background:#181818}button{font:inherit;padding:.5rem 1rem;margin-right:.5rem}</style>
<h1>Mock sign-in</h1><p>This page belongs to the RMA preview. No account is used and nothing is sent to a provider.</p>
<p id="say"><button data-allow="true">Allow</button><button data-allow="false">Cancel</button></p>
<script>for (const b of document.querySelectorAll('button')) b.onclick = async () => {
  await fetch(location.pathname, { method: 'POST', body: JSON.stringify({ allow: b.dataset.allow === 'true' }) })
  document.getElementById('say').textContent = 'Return to RMA. You can close this tab.'
  window.close()
}</script>`

// API fixtures only. Rendering always belongs to the actual src/ components.
const previewApp = ([id, name]) => ({
  id, name, available: true, enabled: true, signed_in: true, version: 'preview',
  // What consoles from before every App could have accounts read.
  app_accounts_supported: id === 'codex',
  ...(APP_ACCOUNTS[id] ? { app_accounts: APP_ACCOUNTS[id] } : {}),
  ...(id === 'codex' ? { sign_in_methods: ['device_code', 'browser_oauth', 'chatgpt_plan'] } : {}),
  custom_endpoint_supported: CHAT_APPS.some(([app]) => app === id),
  honors: { attachments: true, effort: true, model: true, folder_limit: id === 'codex' },
  fast_supported: id === 'claude',
  ...(id === 'claude' ? { prompt_suggestions: true } : {}),
  // The daemon's own rows (canonical_permission_modes in openremote-core).
  permission_modes: [{ w: 'manual', l: 'Manual' }, { w: 'accept_edits', l: 'Accept edits' }, { w: 'plan', l: 'Plan' },
    { w: 'auto', l: 'Auto' }, { w: 'bypass_permissions', l: 'Bypass permissions' }],
  default_permission: 'manual',
})
export const harnesses = [
  ['claude', 'Claude Code'], ['codex', 'Codex'], ['grok', 'Grok Build'],
  ['pi', 'Pi Agent'], ['opencode', 'OpenCode'], ['agy', 'Antigravity'],
  ['muse', 'Muse Code'],
].map(previewApp)

// The `models` scenario: the Apps a connection reaches, each in its own state.
const APP_STATE = {
  claude: { version: '2.1.357' },
  codex: { version: '0.144.0' },
  opencode: { version: '1.9.2', update_available: true, latest_version: '1.9.4' },
  kilo: { version: '7.4.1', signed_in: null },
  pi: { version: '0.72.0' },
  freehand: { version: '0.9.0', signed_in: false, using_api_key: true },
}
const modelApps = CHAT_APPS.map(previewApp).map((app) => ({ ...app, ...APP_STATE[app.id] }))
const sampleModels = {
  claude: [['opus', 'Opus 5.6', { resolved_model: 'claude-opus-5-6' }], ['sonnet', 'Sonnet 5.6', { resolved_model: 'claude-sonnet-5-6' }], ['haiku', 'Haiku 4.5', { resolved_model: 'claude-haiku-4-5' }]],
  codex: [['gpt-5.5', 'GPT-5.5'], ['gpt-5.5-codex', 'GPT-5.5 Codex'], ['gpt-5.5-mini', 'GPT-5.5 mini']],
  opencode: [['opencode/big-pickle', 'Big Pickle'], ['anthropic/claude-sonnet-5-6', 'Claude Sonnet 5.6'], ['openai/gpt-5.5', 'GPT-5.5']],
  kilo: [['kilo/auto', 'Kilo Auto'], ['kilo/x-ai/grok-code', 'Grok Code']],
  pi: [['anthropic/claude-opus-5-6', 'Claude Opus 5.6'], ['openai/gpt-5.5', 'GPT-5.5']],
  freehand: [['gpt-5.5', 'GPT-5.5'], ['gpt-5.5-mini', 'GPT-5.5 mini']],
}

const SCENARIOS = ['default', 'empty', 'error', 'cloud', 'questions', 'attention', 'island', 'showcase', 'team', 'models', 'sidebar', 'bots', 'bot-events', 'first-bot', 'automations', 'limits', 'issues', 'outside', 'search', 'usage', 'media', 'machines']

const sampleMedia = await createMockMedia()

// Dictation as it is in this checkout, so its real page runs in the preview.
const DICTATION = new URL('../../examples/plugins/dictation/', import.meta.url)
const DICTATION_FILES = ['openremote.json', 'dictation.js']
async function dictationPlugin(enabled) {
  const manifest = JSON.parse(await readFile(new URL('openremote.json', DICTATION), 'utf8'))
  return {
    id: 'dictation', name: manifest.name, version: manifest.version, description: manifest.description,
    runtime: manifest.runtime, entry: manifest.entry, powers: manifest.powers, contributes: manifest.contributes,
    scope: 'machine', enabled, source: { kind: 'marketplace', marketplace: 'openremote' },
  }
}

/** `scenario` is the one to start in; the rest sets how long checks and sign-ins take. */
export function createMockBackend({ scenario: first = 'default', ...timing } = {}) {
  let machineProjects = {}
  let scenario, sessions, projects, agentSettings, appSettings, acpApps, pairedPhones, pairingInvite, teams, joined = []
  let recap, apps, dictation, integrationLevel
  const AGENT_CONTEXT = { tab_notes: true, plugin_instructions: true, add_servers: false }
  let agentContext = AGENT_CONTEXT
  let cloudSigningIn
  let usageOut = false
  let usageKind = 'usage'
  let usageAt = Date.now()
  const models = createMockModels(timing)
  const machineMcp = createMachineMcpMock()
  let mockFiles = createMockFiles()
  let mockTerminals = createMockTerminals()
  const mockMachines = createMockMachines()
  const connectedApps = createConnectedAppsMock()
  // A routine that ran while nobody was there: its chat is there, finished.
  function startRun(botId, title) {
    const chat = { ...session(randomUUID(), title, 'claude', `/preview/bots/${botId}`), bot_id: botId, started_by: 'routine', brief_mode: 'interactive' }
    sessions.unshift(chat)
    say(chat, 'user', title)
    say(chat, 'assistant', 'Finished. Two pull requests went in since the last report.')
    status(chat, 'idle')
    return chat
  }
  const say = (chat, role, text) => addEvent(chat, { type: 'message.added', message: { id: randomUUID(), role, text } })
  const mockBots = createMockBots({ startRun })
  const mockTasks = createMockTasks()
  const replies = createMockReplies()
  const mockOutside = createMockOutside({ session, addEvent, add: (chat) => sessions.unshift(chat) })
  const mockSearch = createMockSearch({ chats: () => sessions, outside: () => mockOutside.searched() })
  // A rule run by hand stops at its first command, unless its permission lets it pass.
  const mockRules = createMockRules({
    chatOf: (id) => sessions.find((chat) => chat.id === id),
    startRun(rule, title) {
      const chat = { ...session(randomUUID(), title, rule.harness, rule.workspace), model: rule.model ?? null,
        permission_mode: rule.permission_mode ?? 'default', started_by: 'automation', rule_id: rule.id }
      sessions.unshift(chat)
      say(chat, 'user', rule.task)
      if (rule.permission_mode !== 'bypass_permissions') askApproval(chat)
      else {
        say(chat, 'assistant', 'Finished. Nothing needs your attention.')
        status(chat, 'idle')
      }
      return chat
    },
  })
  const mockLimits = createMockLimits({
    chatOf: (id) => sessions.find((chat) => chat.id === id),
    changed(chat, limit) {
      chat.limit = limit
      tellSession(chat)
    },
    goOn(chat, app) {
      delete chat.limit
      if (app !== chat.harness) changeApp(chat, apps.find((row) => row.id === app))
      tellSession(chat)
      say(chat, 'user', 'continue')
      say(chat, 'assistant', 'Going on where the last reply stopped.')
      status(chat, 'idle')
    },
  })
  // The account the web console signs in to: how many computers it has, how
  // many chats, and whether their RMA is one whose list does not name them.
  let cloud
  function shapeCloud({ machines = 1, chats = 0, older = false, delay = 0 } = {}) {
    cloud = { machines: [DEVICE, 'preview-server', 'preview-laptop'].slice(0, Math.max(1, machines)), older: older === true, delay: Number(delay) || 0, asked: { summary: 0, logs: 0 } }
    const apps = ['claude', 'codex', 'opencode', 'grok', 'pi']
    for (let i = sessions.length; i < chats; i += 1) {
      const folder = i % 4 ? projects[i % projects.length]?.folders[0] : null
      const chat = session(`many-${i}`, `Older chat ${i}: ${['tidy the build script', 'compare the two layouts', 'explain the failing check'][i % 3]}`, apps[i % apps.length], folder ?? null)
      chat.created_at = Date.now() - i * 3_600_000
      say(chat, 'user', chat.title)
      sessions.push(chat)
    }
    sessions.forEach((chat, i) => { chat.machine = chat.executor ?? cloud.machines[i % cloud.machines.length] })
  }
  const previewSelf = { account_id: 'preview-account', email: 'alex@example.test' }
  const sharedChats = createSharedChats({ self: previewSelf })
  // OPENREMOTE_MOCK_UNVERIFIED=1 shows an account that never proved its email.
  const proof = { asked: process.env.OPENREMOTE_MOCK_UNVERIFIED === '1' }
  const streams = new Map()
  let revision = 1
  // What the list shows of a chat changes with these; the words of a reply do not.
  const LISTED = ['session.', 'queue.', 'decision.', 'message.added']
  // The windows that read all their chats on one connection.
  const watchers = new Set()
  const frame = (event) => `id: ${event.seq}\ndata: ${JSON.stringify(event)}\n\n`
  const timers = new Set()
  let autoCompact = 400_000
  function reset(next = 'default', options = {}) {
    mockTasks.reset()
    mockMoves.reset()
    replies.reset()
    mockOutside.reset(next === 'outside')
    mockSearch.reset()
    scenario = next
    joined = []
    apps = next === 'models' ? modelApps : harnesses
    dictation = { enabled: true, values: {} }
    models.reset(next, options)
    machineMcp.reset(options.machineMcp)
    mockFiles = createMockFiles()
    mockTerminals = createMockTerminals()
    mockMachines.reset(options)
    connectedApps.reset(options.appWaiting)
    for (const timer of timers) clearTimeout(timer)
    timers.clear()
    for (const clients of streams.values()) for (const client of clients) client.end()
    streams.clear()
    for (const client of watchers) client.end()
    watchers.clear()
    pairingInvite = null
    const stamp = Date.now() / 1000
    const monday = previousWeekStart(new Date())
    const at = (day, hour) => addDays(monday, day).setHours(hour) / 1000
    recap = {
      turns: [
        { start: at(0, 10), end: at(0, 12), app: 'codex', project: 'Workbench', files_changed: 4, lines_added: 88, lines_removed: 32, commands_run: 5, questions: 1 },
        { start: at(3, 13), end: at(3, 14), app: 'claude', project: 'Workbench', files_changed: 2, lines_added: 36, lines_removed: 7, commands_run: 2, questions: 0 },
      ],
      decisions: [{ app: 'codex', date: at(0, 11), decision: 'allow' }],
      prefs: { enabled: true, hide_projects: false, last_shown_week: '' },
    }
    sharedChats.reset()
    teams = next === 'cloud' ? [
      { id: 'product', name: 'Product Team', domain: 'example.test', link: { url: 'https://rma.sh/join#orl_preview', role: 'member' }, join_role: 'member', ...previewCrowd(previewSelf, 299, 40), apps: [
        { app: 'claude', method: 'company_plan', note: 'Sign in with your work Google account. The company plan covers everyone on the team.', url: 'https://claude.ai/login', recommended: true, updated_at: stamp - 3 * DAY },
        { app: 'codex', method: 'gateway', note: 'Point Codex at the company gateway. Ask in #platform for a gateway account.', url: 'https://example.test/gateway', recommended: true, updated_at: stamp - 9 * DAY },
        { app: 'opencode', method: 'personal', note: 'Optional. Use your own provider account if you want it.', url: null, recommended: true, updated_at: stamp - 20 * DAY },
      ] },
      previewTeam('design', 'Design Team', previewSelf, 'member', [['preview-ria', 'ria@example.test', 'owner']]),
      previewTeam('research', 'Research', previewSelf, 'viewer', [['preview-noor', 'noor.haddad@example.test', 'owner']]),
      // A real id, as links to a team carry.
      previewTeam('5b0c3a52-7f3e-4c0e-9d55-2f6a1c9e8b10', 'Weekend Project', previewSelf, 'owner', [['preview-ana', 'ana@example.test', 'admin'], ['preview-bo', 'bo@example.test', 'member']], {
        invites: [
          { id: 'preview-w1', email: 'cy@example.test', role: 'member', expires_at: stamp + 6.9 * DAY, mail: 'sent', mailed_at: stamp - 7300, invited_by: previewSelf.email },
          { id: 'preview-w2', email: 'dee@example.test', role: 'viewer', expires_at: stamp + 6 * DAY, mail: 'failed', mailed_at: null, invited_by: previewSelf.email },
        ],
        expired: [{ id: 'preview-w3', email: 'eli@example.test', role: 'member', expires_at: stamp - DAY, mail: 'sent', mailed_at: stamp - 8 * DAY }],
      }),
      // Not joined yet: an invitation to your email, and a team open to your domain.
      previewTeam('support', 'Support', null, null, [['preview-ola', 'ola@example.test', 'owner'], ['preview-max', 'max@example.test', 'member']],
        { invites: [{ id: 'preview-offer', email: previewSelf.email, role: 'member', expires_at: stamp + 5 * DAY }] }),
      previewTeam('platform', 'Platform', null, null, [['preview-ines', 'ines@example.test', 'owner'], ['preview-tom', 'tom@example.test', 'admin']],
        { domain: 'example.test', join_role: 'member' }),
    ] : []
    const now = Date.now()
    pairedPhones = next === 'cloud' ? [
      { id: 'guest-1', name: 'moreweb', paired_at: now - 8 * 24 * 60 * 60_000 },
      { id: 'guest-2', name: 'Phone browser', paired_at: now - 14 * 60 * 60_000 },
      { id: 'guest-3', name: 'Phone browser', paired_at: now - 21 * 60_000 },
    ] : []
    projects = next === 'empty' ? [] : next === 'issues' ? GITHUB_PROJECTS.map((project) => ({ ...project })) : [
      { id: 'rma', name: 'RMA', folders: ['/preview/rma'] },
      { id: 'website', name: 'Website', folders: ['/preview/website'] },
    ]
    sessions = next === 'empty' ? [] : [
      session('design-review', 'Polish the chat composer', 'claude', '/preview/rma'),
      session('navigation', 'Simplify navigation', 'codex', '/preview/rma'),
      session('landing-page', 'Explore the landing page', 'grok', '/preview/website'),
    ]
    machineProjects = next === 'machines' ? structuredClone(MACHINE_PROJECTS) : {}
    if (next === 'machines') {
      const at = (id, title, app, state) => Object.assign(session(id, title, app, MACHINE_PROJECTS[state.executor][0].folders[0]), state, { machine: state.executor })
      sessions.push(
        at('m-tax', 'Fix checkout tax', 'claude', { executor: 'hetzner-1', status: 'working' }),
        at('m-hooks', 'Add retry to webhooks', 'codex', { executor: 'hetzner-1' }),
        at('m-train', 'Tune the ranking model', 'claude', { executor: 'gpu-box', status: 'working' }),
        at('m-icons', 'Redraw the icons', 'claude', { executor: 'studio', status: 'working' }),
      )
      // A lead here, with workers here and on two servers.
      const worker = (id, title, app, extra = {}) => ({
        ...session(id, title, app, '/preview/rma'), status: 'working', ...extra,
        parent: { chat: 'm-lead', depth: 1, spawned_at: stamp, workspace_mode: 'worktree', worktree_branch: `team/${id}`, ...extra.parent },
      })
      const away = (executor) => ({ executor, machine: executor, workspace: `/srv/rma/worktrees/${executor}` })
      sessions.push(
        { ...session('m-lead', 'Speed up the search', 'claude', '/preview/rma'), executor: DEVICE },
        worker('m-bench', 'Run the search benchmarks', 'codex', away('hetzner-1')),
        worker('m-index', 'Rebuild the index with the large data set and compare it', 'claude', away('gpu-box')),
        worker('m-docs', 'Update the search guide', 'opencode', { status: 'idle', executor: DEVICE }),
      )
    }
    if (next === 'machines') {
      const said = { id: 'm-tax-said', role: 'assistant', text: 'The rounding error is in `tax.ts`. I fixed it and started the site: http://localhost:3000/checkout', turn: 0 }
      addEvent(sessions.find((chat) => chat.id === 'm-tax'), { type: 'message.added', message: said })
      askApproval(sessions.find((chat) => chat.id === 'm-hooks'), 'npm run migrate')
      askMachine(sessions.find((chat) => chat.id === 'm-lead'), 'studio', 'studio-mac')
    }
    mockBots.reset()
    if (next === 'showcase') {
      const workspace = '/preview/calendar'
      projects = [{ id: 'calendar', name: 'Calendar', folders: [workspace] }]
      sessions = [
        session('parser-review', 'Fix invalid calendar dates', 'codex', workspace),
        session('release-review', 'Review the release branch', 'claude', workspace),
        session('docs', 'Document date validation', 'grok', workspace),
        session('fixtures', 'Check leap-year fixtures', 'opencode', workspace),
        session('changelog', 'Draft the release notes', 'claude', workspace),
        session('timezone', 'Audit timezone offsets', 'codex', workspace),
        session('exports', 'Test calendar exports', 'opencode', workspace),
      ]
      const reviewer = createBotFromTemplate('pr-reviewer', { id: 'pr-reviewer', name: 'PR Reviewer', now })
      reviewer.suggestions = []
      reviewer.automations = [{
        id: 'review-opened-pr', name: 'Review new pull requests', trigger_type: 'event',
        schedule_or_event: 'pull_request.opened', paused: false,
      }]
      reviewer.threads = [{
        id: 'calendar-pr-48', status: 'needs_you', title: 'Post a comment on PR #48?',
        summary: 'The parser rejects February 30 now. Suggest adding 1900 and 2000 as regression cases for century leap years.',
        connector: 'github', guard_action: 'ask', quick_replies: ['Post comment', 'Keep as draft'],
        updated_at: now - 4 * 60_000,
      }]
      mockBots.reset({ bots: [reviewer, createBotFromTemplate('release-notes-drafter', { now })] })
    }
    if (next === 'team') {
      // With a model and an effort of its own, so its chat box shows all it can.
      const lead = { ...session('team-lead', 'Rename a chat from its header', 'claude', '/preview/rma'), model: 'claude-sonnet-5-6', effort: 'high' }
      const worker = (id, title, harness, state, extra = {}) => ({
        ...session(id, title, harness, '/preview/rma'), status: state,
        parent: { chat: 'team-lead', depth: 1, spawned_at: stamp, ...extra },
      })
      sessions = [lead,
        worker('team-1', 'Write the rename tests', 'opencode', 'working'),
        worker('team-2', 'Update the shortcuts guide', 'codex', 'waiting'),
        worker('team-3', 'Check renaming on a phone', 'opencode', 'idle', { workspace_mode: 'worktree', worktree_branch: 'team/phone-rename' }),
        worker('team-4', 'Review keyboard access', 'claude', 'stopped'),
      ]
    }
    // One chat per way a source can stand: a server, a plan, the App's own,
    // one that stopped answering and one that was removed.
    if (next === 'models') {
      const chat = (id, title, harness, extra) => ({ ...session(id, title, harness, '/preview/rma'), ...extra })
      sessions = [
        chat('server-chat', 'Fix the login redirect', 'claude', { endpoint_id: 'my-server', model: 'qwen3-coder-30b' }),
        chat('plan-chat', 'Write the import tests', 'codex', { endpoint_id: 'chatgpt-personal', model: 'gpt-5.5' }),
        chat('own-chat', 'Tidy the settings page', 'opencode', { model: 'opencode/big-pickle' }),
        chat('offline-chat', 'Summarize the error logs', 'kilo', { endpoint_id: 'gpu-box', model: 'qwen3-coder-30b' }),
        chat('removed-chat', 'Draft the release notes', 'pi', { endpoint_id: 'old-laptop', model: 'llama-3.3-70b' }),
        // Added accounts: one ready, one signed out and one deleted.
        chat('account-chat', 'Plan the team dashboard', 'claude', { app_account_id: 'claude-team' }),
        chat('signed-out-chat', 'Update the client report', 'claude', { app_account_id: 'claude-old' }),
        chat('deleted-account-chat', 'Check the old billing export', 'claude', { app_account_id: 'claude-gone' }),
      ]
    }
    // Enough of everything the sidebar draws to see it full.
    if (next === 'sidebar') {
      projects = [
        { id: 'atlas', name: 'Atlas', folders: ['/preview/atlas'] },
        { id: 'storefront', name: 'Storefront', folders: ['/preview/storefront'] },
        { id: 'field-notes', name: 'Field notes', folders: ['/preview/field-notes'] },
        { id: 'billing', name: 'Billing export', folders: ['/preview/billing'] },
      ]
      const chat = (id, title, harness, project, extra) =>
        ({ ...session(id, title, harness, project ? `/preview/${project}` : null), ...extra })
      const worker = (id, title, harness, spawned, state) =>
        chat(id, title, harness, 'atlas', { status: state, parent: { chat: 'atlas-map', depth: 1, spawned_at: spawned } })
      sessions = [
        chat('atlas-map', 'Redraw the map tiles when the zoom changes', 'claude', 'atlas'),
        chat('store-cart', 'Keep the cart after signing in', 'codex', 'storefront'),
        chat('atlas-search', 'Search places by postcode', 'codex', 'atlas'),
        chat('loose-names', 'Compare three names for the release', 'claude', null),
        chat('atlas-offline', 'Cache the last region for offline use and show how old it is', 'opencode', 'atlas'),
        chat('loose-rtl', 'ترتيب المحادثات في الشريط الجانبي حسب آخر رسالة أرسلتها', 'claude', null),
        chat('store-tax', 'Show prices with tax included', 'claude', 'storefront', { status: 'failed' }),
        chat('atlas-export', 'Export a route as GPX', 'claude', 'atlas'),
        chat('billing-csv', 'Split invoices by month', 'codex', 'billing'),
        chat('atlas-legend', 'Explain the legend colors', 'grok', 'atlas'),
        chat('loose-shell', 'Why does my shell start slowly?', 'codex', null),
        chat('atlas-units', 'Switch between miles and kilometers', 'pi', 'atlas'),
        chat('store-photos', 'Load product photos in order', 'opencode', 'storefront'),
        chat('loose-regex', 'A regular expression for ISO dates', 'grok', null),
        worker('atlas-tiles', 'Measure the tile cache', 'codex', stamp - 120, 'working'),
        worker('atlas-check', 'Check the redraw on a slow phone', 'opencode', stamp - 60, 'idle'),
      ]
    }
    // What people have with their bots today, and the lists it must leave.
    const bots = ['bots', 'bot-events', 'search'].includes(next) ? botsScenario({ session, now }) : null
    if (bots) {
      if (next === 'bot-events') Object.assign(bots, { routines: eventRoutines({ now }), ghNeeds: 'gh_signed_out' })
      if (next === 'search') bots.chats.push(...searchChats({ session, now }))
      mockBots.reset(bots)
      projects = bots.projects
      sessions = bots.chats.map(({ lines: _lines, ago: _ago, ...chat }) => chat)
    }
    const saved = next === 'automations' ? rulesScenario({ session, now }) : null
    if (saved) sessions = saved.chats.map(({ asks: _asks, ...chat }) => chat)
    mockRules.reset(saved?.rules)
    const atLimit = next === 'limits' ? limitsScenario({ session, now }) : null
    if (atLimit) sessions = atLimit.chats
    mockLimits.reset(atLimit?.saved)
    // Listed newest first, an hour apart, so every sort has something to sort.
    sessions.forEach((chat, i) => { chat.created_at = now - i * 3_600_000 })
    acpApps = []
    cloudSigningIn = false
    appSettings = {
      opencode: {
        primary_path: 'C:\\Users\\you\\.config\\opencode\\opencode.json',
        settings: {
          model: 'openai/gpt-5.5',
          agent: { reviewer: { description: 'Reads a change before it goes in.' } },
          provider: { lab: { name: 'Lab server', models: { 'qwen3-coder': {} } } },
          providers: { openrouter: { settings: { apiKey: '__RMA_REDACTED__' } } },
          permissions: { bash: 'ask' },
        },
        auth: {
          accounts: [
            { id: 'cred-1', provider: 'openai', label: 'you@example.com', active: true },
            { id: 'cred-2', provider: 'openai', label: 'work@example.com', active: false },
            { id: 'cred-3', provider: 'anthropic', label: 'API key', active: true },
          ],
          api_keys: [{ name: 'openrouter', provider: 'openrouter', source: 'opencode_json' }],
        },
      },
      pi: { primary_path: 'settings.json', secondary_path: 'models.json', settings: {}, models_config: { providers: {} } },
      freehand: { primary_path: 'config.toml', settings: { connections: {} } },
    }
    integrationLevel = 'standard'
    agentContext = AGENT_CONTEXT
    agentSettings = { harnesses: [], tools: true, max_depth: 2, max_children: 4, max_live: 8, permissions: {}, machines: { 'hetzner-1': true, 'gpu-box': true } }
    for (const chat of sessions) {
      if (next === 'showcase') continue
      if (bots) {
        const { lines, ago } = bots.chats.find((each) => each.id === chat.id)
        for (const { role, text } of lines) say(chat, role, text)
        Object.assign(chat, { created_at: now - ago, updated_at: now - ago, ...(chat.started_by || chat.parent ? {} : { last_prompt_at: now - ago }) })
        continue
      }
      addEvent(chat, { type: 'message.added', message: { id: randomUUID(), role: 'user', text: chat.title } })
      // The three ways an App can report its context: with a limit, without
      // one, and not at all yet.
      if (chat.id === 'team-lead') addEvent(chat, { type: 'context.used', used: 40_307, window: 1_000_000 })
      if (chat.id === 'team-1') addEvent(chat, { type: 'context.used', used: 14_805 })
      if (chat.id === 'design-review') {
        addEvent(chat, { type: 'tool.started', name: 'write', turn: 1, input: { path: '/preview/rma/hello.md', content: '# Hello\n\nThis file is sample data.\n\n- Created from a tool event\n- Expand to inspect the content\n' } })
        addEvent(chat, { type: 'tool.result', name: 'write', turn: 1, output: 'Created file successfully: hello.md', is_error: false })
        addEvent(chat, { type: 'tool.started', name: 'Edit', turn: 1, input: { file_path: '/preview/rma/src/App.jsx', old_string: 'const greeting = "Hello"\nreturn greeting', new_string: 'const greeting = "Welcome back"\nreturn greeting' } })
        addEvent(chat, { type: 'tool.result', name: 'Edit', turn: 1, output: 'Updated successfully', is_error: false })
      }
      if (next === 'media' && chat.id === 'design-review') {
        for (const event of sampleMedia.script()) addEvent(chat, event)
        continue
      }
      addEvent(chat, { type: 'message.added', message: { id: randomUUID(), role: 'assistant', text: 'This is sample conversation data in the actual RMA UI. Open the + menu, change models, or send a message to inspect the interaction.' } })
    }
    for (const { id, asks } of saved?.chats ?? []) if (asks) askApproval(sessions.find((chat) => chat.id === id), asks)
    // Two Apps at work, for the island's faces and step line.
    if (next === 'island') {
      for (const [chat, command] of [[sessions[1], 'npm test'], [sessions[2], 'npm run build']]) {
        addEvent(chat, { type: 'message.added', message: { id: randomUUID(), role: 'user', text: 'Carry on' } })
        status(chat, 'working')
        addEvent(chat, { type: 'tool.started', name: 'Read', turn: 2, input: { file_path: '/preview/rma/src/App.jsx' } })
        addEvent(chat, { type: 'tool.result', name: 'Read', turn: 2, output: 'ok', is_error: false })
        addEvent(chat, { type: 'tool.started', name: 'Edit', turn: 2, input: { file_path: '/preview/rma/src/App.jsx', old_string: 'const ready = false\nreturn ready', new_string: 'const ready = true\nconst since = Date.now()\nreturn ready' } })
        addEvent(chat, { type: 'tool.result', name: 'Edit', turn: 2, output: 'Updated successfully', is_error: false })
        addEvent(chat, { type: 'tool.started', name: 'Bash', turn: 2, input: { command } })
      }
    }
    if (next === 'team') {
      const [, , guide, phone, review] = sessions
      const question = 'Should the guide show the Windows keys, the Mac keys, or both?'
      addEvent(guide, { type: 'decision.requested', decision: {
        id: 'preview-team-question', turn: 1, kind: 'question', state: 'pending', tool_name: 'AskUserQuestion', created_at: now,
        harness_request: { tool_name: 'AskUserQuestion', openremote_question_v1: true, input: { questions: [{
          question, header: 'Keys', multiSelect: false,
          options: [{ label: 'Both', description: 'Two columns' }, { label: 'Windows', description: 'One column' }, { label: 'Mac', description: 'One column' }],
        }] } },
        options: [{ id: 'Both', label: 'Both' }, { id: 'Windows', label: 'Windows' }, { id: 'Mac', label: 'Mac' }],
      } })
      phone.updated_at = now - 4 * 60_000
      review.updated_at = now - 2 * 3_600_000
    }
    if (next === 'showcase') {
      const [parser, review, docs, fixtures, changelog, timezone, exports] = sessions
      say(parser, 'user', 'Reject impossible dates before they reach the calendar. Add a regression test and ask me before committing.')
      say(parser, 'assistant', 'The parser no longer rolls February 30 into March. I added regression tests for invalid month lengths and leap years. All nine tests pass.')
      addEvent(parser, { type: 'decision.requested', decision: {
        id: 'preview-parser-commit', turn: 1, kind: 'approval', state: 'pending',
        created_at: now, tool_name: 'commandExecution',
        harness_request: { input: { command: 'git commit -m "Reject invalid calendar dates"', description: 'Commit the parser fix and regression tests' } },
        options: [{ id: 'allow', label: 'Allow' }, { id: 'deny', label: 'Deny' }],
      } })
      status(parser, 'waiting')
      say(review, 'user', 'Review the date parser changes for the next calendar release.')
      say(review, 'assistant', 'I checked the patch against the input format. The round-trip check catches overflow without changing valid ISO dates. I’d keep this release focused on validation and leave timezone normalization for a follow-up.')
      say(docs, 'user', 'Explain what happens when an imported date is invalid.')
      say(docs, 'assistant', 'The import report now shows the original row and explains why the date was rejected. I’m updating the examples in the import guide.')
      say(fixtures, 'user', 'Check the leap-year fixtures against the new parser.')
      say(fixtures, 'assistant', '**All 9 tests passed.** February 29 is accepted in leap years; February 30 and April 31 are rejected.')
      say(changelog, 'assistant', 'The release note now describes the validation change and what users see on import.')
      say(timezone, 'assistant', 'Checking offset handling at the end-of-day boundary.')
      say(exports, 'assistant', 'The exported dates round-trip without a timezone shift.')
      status(docs, 'running')
      status(timezone, 'running')
      review.updated_at = now - 17 * 60_000
      fixtures.updated_at = now - 34 * 60_000
      changelog.updated_at = now - 47 * 60_000
      exports.updated_at = now - 61 * 60_000
    }
    if (next === 'questions' || next === 'attention') {
      const chat = sessions[0]
      const questions = [
        { question: 'Which storage should the first version use?', options: [
          { label: 'SQLite (recommended)', description: 'Keep setup to a single file.' },
          { label: 'Postgres', description: 'Share one database between machines.' },
        ] },
        { question: 'What should the first release include?', multiSelect: true, options: [
          { label: 'Daily backups', description: 'Keep one restore point per day.' },
          { label: 'Export', description: 'Let people take their data with them.' },
        ] },
      ]
      addEvent(chat, { type: 'decision.requested', decision: {
        id: 'preview-question', turn: 1, kind: 'question', state: 'pending', tool_name: 'AskUserQuestion',
        created_at: Date.now(),
        harness_request: { tool_name: 'AskUserQuestion', input: { questions },
          openremote_question_v1: true, openremote_question_v2: true, openremote_question_free_reply: true },
        options: questions[0].options.map(({ label }) => ({ id: label, label })),
      } })
      chat.queue = [{ id: 'preview-queue', text: 'Already queued before the question' }]
      status(chat, 'waiting')
      if (next === 'attention') {
        chat.title = 'Polish the chat composer and keyboard shortcuts'
        const approval = {
          id: 'preview-approval', turn: 1, kind: 'approval', state: 'pending',
          created_at: Date.now() + 1, tool_name: 'commandExecution',
          harness_request: { command: 'npm test -- --test-name-pattern=navigation' },
          options: [{ id: 'allow', label: 'Allow' }, { id: 'deny', label: 'Deny' }],
        }
        addEvent(sessions[1], { type: 'decision.requested', decision: approval })
        status(sessions[1], 'waiting')
        addEvent(chat, { type: 'decision.requested', decision: {
          ...approval, id: 'preview-second-approval', created_at: approval.created_at + 1,
        } })
      }
    }
    shapeCloud()
  }
  function session(id, title, harness, workspace) {
    return { id, title, harness, workspace, status: 'idle', created_at: Date.now(), updated_at: Date.now(), events: [], queue: [], permission_mode: 'default' }
  }
  // A command waiting for a yes, in any chat, as an App asks for one.
  function askApproval(chat, command = 'npm test') {
    addEvent(chat, { type: 'decision.requested', decision: {
      id: randomUUID(), turn: 1, kind: 'approval', state: 'pending', created_at: Date.now(), tool_name: 'commandExecution',
      harness_request: { command }, options: [{ id: 'allow', label: 'Allow' }, { id: 'deny', label: 'Deny' }],
    } })
    status(chat, 'waiting')
  }
  // RMA's own question, asked the first time an agent wants another machine.
  function askMachine(chat, id, name) {
    addEvent(chat, { type: 'decision.requested', decision: {
      id: randomUUID(), turn: 1, kind: 'approval', state: 'pending', created_at: Date.now(), tool_name: null,
      harness_request: {
        openremote_from_subagent: true, openremote_machine: { id, name },
        title: `Let agents start workers on ${name}?`,
        description: `The worker gets this project's committed files on ${name}, and runs there with the permission workers have here. Its work comes back as a branch. This holds for every agent on this computer.`,
      },
      options: [{ id: 'allow', label: 'Allow' }, { id: 'deny', label: "Don't allow" }],
    } })
    status(chat, 'waiting')
  }
  function addEvent(chat, data) {
    const event = { ...data, seq: (chat.events.at(-1)?.seq ?? 0) + 1, at: Date.now() }
    chat.events.push(event)
    chat.updated_at = event.at
    for (const res of streams.get(chat.id) ?? []) res.write(frame(event))
    for (const res of watchers) if (res.watched.has(chat.id)) res.write(`event: ${chat.id}\n${frame(event)}`)
    if (!LISTED.some((kind) => data.type.startsWith(kind))) return
    revision += 1
    for (const res of streams.get('workspace') ?? []) res.write(`data: {"rev":${revision}}\n\n`)
  }
  const mockMoves = createMockMoves({
    machines: () => mockMachines.devices(),
    arrive(chat, machine, folder) {
      const there = Object.assign(session(randomUUID(), chat.title, chat.harness, folder), { machine, executor: machine === DEVICE ? undefined : machine, model: chat.model })
      there.events = chat.events.map((event) => ({ ...event }))
      sessions.unshift(there)
      addEvent(there, { type: 'note.added', text: `This chat came from ${chat.machine ?? 'Preview desktop'}.` })
      return there
    },
    changed(chat) {
      const { events: _events, ...row } = chat
      addEvent(chat, { type: 'session.updated', session: row })
    },
  })
  function status(chat, value) {
    chat.status = value
    addEvent(chat, { type: 'session.status_changed', status: value })
    if (value === 'idle') {
      moveToNextApp(chat)
      suggest(chat)
    }
  }
  // Claude Code guesses the next message a moment after a reply.
  function suggest(chat) {
    if (!apps.find((row) => row.id === chat.harness)?.prompt_suggestions || !chat.events.some((e) => e.type === 'message.added')) return
    const timer = setTimeout(() => {
      timers.delete(timer)
      if (chat.status !== 'idle' || !sessions.includes(chat)) return
      const said = chat.events.filter((e) => e.type === 'message.added').length
      const text = ['run the tests and fix what fails', 'now write a test that covers the empty state, the error state and the slow connection, then commit it'][Math.floor(said / 2) % 2]
      addEvent(chat, { type: 'prompt.suggested', turn: chat.events.length, text })
    }, 1200)
    timers.add(timer)
  }
  function tellSession(chat) {
    const { events: _history, ...session } = chat
    addEvent(chat, { type: 'session.updated', session })
  }
  const refuseAccount = (res) => reply(res, { error: 'This account is not signed in on this machine.' }, 409)
  function changeApp(chat, app, account) {
    const from = apps.find(row => row.id === chat.harness)?.name ?? chat.harness
    delete chat.endpoint_id
    Object.assign(chat, { harness: app.id, model: null, effort: null,
      fast: false, harness_session_ref: null, carry_transcript: chat.events.length + 1 })
    if (account) chat.app_account_id = account
    else delete chat.app_account_id
    addEvent(chat, { type: 'note.added', text: `Switched from ${from} to ${app.name}. Your next message starts a fresh App session with earlier messages as context.` })
  }
  // A pick made during a reply: the chat moves when the reply ends, then sends
  // what was queued behind it.
  function moveToNextApp(chat) {
    const next = chat.next_app
    if (!next || ['running', 'working', 'waiting'].includes(chat.status)) return
    delete chat.next_app
    if (next.harness !== chat.harness) changeApp(chat, apps.find(row => row.id === next.harness), next.app_account_id)
    if (next.endpoint_id) chat.endpoint_id = next.endpoint_id
    else delete chat.endpoint_id
    if (next.model) chat.model = next.model
    tellSession(chat)
    const [first, ...rest] = chat.queue
    if (!first || chat.queue_paused) return
    chat.queue = rest
    addEvent(chat, { type: 'queue.changed', queue: rest, paused: false })
    addEvent(chat, { type: 'message.added', message: { id: randomUUID(), role: 'user', text: first.text, turn: chat.events.length } })
    addEvent(chat, { type: 'message.added', message: { id: randomUUID(), role: 'assistant', text: `Sample reply from ${chat.harness}.`, turn: chat.events.length } })
    status(chat, 'idle')
  }
  function pendingDecisions(chat) {
    const resolved = new Set(chat.events
      .filter(event => ['decision.responded', 'decision.retired'].includes(event.type))
      .map(event => event.decision_id))
    return chat.events
      .filter(event => event.type === 'decision.requested' && !resolved.has(event.decision.id))
      .map(event => event.decision)
  }
  // A page opened with `?mobile` is the account's phone: it runs no chats, so
  // every chat it lists belongs to one of the account's computers.
  const fromPhone = (req) => /[?&]mobile\b/.test(req.headers?.referer ?? '')
  const PHONE = { id: 'preview-phone', name: 'Preview phone', kind: 'phone', platform: 'android', app_version: '0.6.24', online: true }
  const computers = () => cloud.machines.map((id, i) => ({
    id, name: ['Preview desktop', 'Studio server', 'Travel laptop'][i], kind: 'machine', platform: i ? 'linux' : 'windows', app_version: '0.6.24', online: true,
  }))
  function sessionIndexRow(chat) {
    const pending = chat.status === 'waiting'
      ? pendingDecisions(chat).filter(d => d.harness_request.openremote_nonblocking_question !== true)
      : []
    const [first] = pending
    const text = first?.kind === 'question'
      ? first.harness_request.input?.questions?.[0]?.question ?? null
      : null
    return { ...chat, attention_head: (chat.events.at(-1)?.seq ?? 0) + 1, attention: first ? {
      id: first.id, kind: first.kind, since: first.created_at, count: pending.length, text,
    } : null }
  }
  const reply = (res, body, code = 200) => {
    if (code === 204) {
      res.writeHead(204, { 'Cache-Control': 'no-store' })
      return res.end()
    }
    res.writeHead(code, { 'Content-Type': 'application/json', 'Cache-Control': 'no-store' })
    res.end(JSON.stringify(body))
  }
  async function handle(req, res) {
    try {
      const url = new URL(req.url, 'http://localhost')
      // The web console asks the Cloud for Teams itself, not through a computer.
      const webTeams = /^\/teams(\/|$)/.test(url.pathname)
      const path = webTeams ? '/cloud' + url.pathname : url.pathname.replace(/^\/devices\/[^/]+/, '')
      const method = req.method
      // The web console says which computer of the account it asks.
      const device = req.headers?.['x-preview-machine'] || url.pathname.match(/^\/devices\/([^/]+)/)?.[1] || DEVICE
      if (path.startsWith('/machine/files/') || path === '/machine/terminals' || path.startsWith('/machine/terminals/')) {
        const parts = []
        for await (const part of req) parts.push(part)
        const answer = await (path.startsWith('/machine/files/') ? mockFiles : mockTerminals).answer({ method, path, query: url.searchParams, machine: device, raw: Buffer.concat(parts) })
        if (answer.bytes) return res.writeHead(200, { 'Content-Type': 'application/octet-stream' }).end(answer.bytes)
        return reply(res, answer.body, answer.status)
      }
      let body = {}
      if (method !== 'GET' && method !== 'HEAD') {
        let raw = ''
        for await (const part of req) {
          raw += part
          if (raw.length > 75 * 1024 * 1024) return reply(res, { error: 'Preview request too large' }, 413)
        }
        if (raw) body = JSON.parse(raw)
      }
      if (path === '/__preview/reset' && method === 'POST') {
        if (!SCENARIOS.includes(body.scenario ?? 'default')) return reply(res, { error: 'Unknown preview scenario' }, 400)
        if (body.machine_mcp !== undefined && !MACHINE_MCP_STATES.includes(body.machine_mcp)) return reply(res, { error: 'Unknown Machine MCP state' }, 400)
        reset(body.scenario, { chatgptSharing: body.chatgpt_sharing !== false, machineMcp: body.machine_mcp, appWaiting: body.app_waiting === true, crowd: Number(body.crowd) || 0, alone: body.alone === true })
        return reply(res, { ok: true, scenario })
      }
      if (path === '/__preview/files') {
        mockFiles.shape(body)
        return reply(res, { ok: true })
      }
      if (path === '/__preview/terminals') {
        mockTerminals.shape(body)
        return reply(res, { ok: true })
      }
      if (path === '/__preview/moves') {
        mockMoves.shape(body)
        return reply(res, { ok: true })
      }
      if (path === '/__preview/status') {
        status(sessions.find((chat) => chat.id === body.chat), body.status)
        return reply(res, { ok: true })
      }
      if (path === '/moves/expect') {
        mockMoves.expect(body)
        return reply(res, null, 204)
      }
      if (path === '/__preview/cloud') {
        if (method === 'POST') shapeCloud(body)
        return reply(res, { ok: true, ...cloud })
      }
      if (scenario === 'machines') {
        const asked = url.pathname.match(/^\/devices\/([^/]+)/)?.[1] ?? (device === DEVICE ? null : device)
        if (path === '/cloud') return reply(res, { state: 'online', error: null, sign_in_revision: 0, sign_in_pending: false,
          device: fromPhone(req) ? PHONE : mockMachines.devices().find((row) => row.id === DEVICE), account: { id: 'preview-account', name: 'Alex', email: 'alex@example.test' } })
        if (path === '/cloud/devices') return reply(res, { devices: [...mockMachines.devices(), ...(fromPhone(req) ? [PHONE] : []), ...joined] })
        const answer = mockMachines.answer({ method, path, device: asked, body })
        if (answer?.missing) return reply(res, { error: 'Not found', code: answer.code }, answer.status ?? 404)
        if (answer) return reply(res, answer)
        // One server has nothing yet, another has an App that is signed out.
        if (path === '/machines' && asked) return reply(res, [{ machine: { id: asked, name: asked, platform: 'linux', status: 'online', this_machine: true }, sessions: [], presence: [],
          harnesses: harnesses.map((app) => ({ ...app, available: asked === 'studio' ? false : ['claude', 'codex'].includes(app.id), signed_in: app.id !== 'codex' })),
          installable: harnesses.map((app) => ({ harness_id: app.id, command: `install ${app.id}` })) }])
      }
      if (scenario === 'error') return reply(res, { error: 'Simulated preview service error' }, 503)
      if (path === '/healthz') return reply(res, { ok: true, version: 'mock-preview' })
      if (path === '/chat-events') {
        const watch = (url.searchParams.get('watch') ?? '').split(',').map((one) => one.split(':'))
        res.writeHead(200, { 'Content-Type': 'text/event-stream', 'Cache-Control': 'no-cache', Connection: 'keep-alive' })
        res.write(': mock preview\n\n')
        for (const [id, after = 0] of watch) {
          const chat = sessions.find((s) => s.id === id)
          if (!chat) res.write(`event: ${id}\ndata: {"type":"stream_gone"}\n\n`)
          else for (const e of chat.events.filter((e) => e.seq > Number(after))) res.write(`event: ${id}\n${frame(e)}`)
        }
        res.watched = new Set(watch.map(([id]) => id))
        watchers.add(res)
        const heartbeat = setInterval(() => res.write(': keepalive\n\n'), 10000)
        res.on('close', () => { clearInterval(heartbeat); watchers.delete(res) })
        return
      }
      if (path === '/capabilities') return reply(res, { daemon: 'preview', harnesses: apps, integration_level: integrationLevel, chat_app_switch: integrationLevel !== 'direct', chat_next_app: true, app_account_choice: true })
      if (path === '/integration-mode') {
        // As the daemon does: the retired level is Standard.
        if (method === 'PUT') integrationLevel = body.integration_level === 'direct' ? 'direct' : 'standard'
        return reply(res, { integration_level: integrationLevel, chat_app_switch: integrationLevel !== 'direct' })
      }
      if (path === '/agent-context') {
        if (method === 'PUT') agentContext = body
        return reply(res, { current: agentContext, defaults: AGENT_CONTEXT })
      }
      if (path === '/native-chats/search' && method === 'GET') {
        const { body: answer, status } = await mockSearch.answer(url.searchParams, { other: true })
        return reply(res, answer, status)
      }
      if (scenario === 'media' && method === 'GET') {
        const answer = sampleMedia.answer(path, url.searchParams)
        if (answer?.bytes) return res.writeHead(200, { 'Content-Type': answer.mime }).end(answer.bytes)
        if (answer) return reply(res, answer.body ?? { error: answer.error }, answer.code)
      }
      if (scenario === 'outside') {
        if (path === '/__preview/outside' && method === 'POST') {
          mockOutside.set(body.open !== false)
          return reply(res, { ok: true })
        }
        const answer = mockOutside.handle(method, path, url.searchParams, body, res)
        if (answer?.picture) return res.writeHead(200, { 'Content-Type': 'image/png' }).end(answer.picture)
        if (answer?.body) return reply(res, answer.body, answer.status)
        if (answer) return undefined
      }
      // One more at work in a terminal, for the island.
      if (scenario === 'island' && path === '/native-chats') return reply(res, {
        epoch: 'preview', revision: 1, sources: [], total: 1, next: null,
        rows: [{ id: 'a'.repeat(32), source_id: 'preview', app: 'claude', title: 'Tidy the release script', cwd: '/preview/rma', updated_at: Date.now(), archived: false, conflict: false, generation: 'a', running: true }],
      })
      // The Apps' own history: a bot's chat RMA has already, and one from a terminal.
      if (['bots', 'bot-events', 'search'].includes(scenario) && path === '/native-chats') {
        const row = (letter, title, more) => ({ id: letter.repeat(32), source_id: 'preview', app: 'claude', title, cwd: '/preview/rma', updated_at: Date.now() - 3_600_000, archived: false, conflict: false, generation: letter, running: false, ...more })
        return reply(res, { epoch: 'preview', revision: 1, sources: [], total: 2, next: null,
          rows: [row('b', 'Compare the two map libraries', { managed: true }), row('c', 'Asked in a terminal')] })
      }
      if (['island', 'bots', 'bot-events', 'search'].includes(scenario) && path === '/native-chats/stream') {
        res.writeHead(200, { 'content-type': 'text/event-stream', 'cache-control': 'no-cache' })
        res.write('data: {"epoch":"preview","rev":1}\n\n')
        return undefined
      }
      if (scenario === 'island' && /^\/native-chats\/[a-f0-9]{32}\/history$/.test(path)) return reply(res, {
        items: [{ id: 1, role: 'user', text: 'Tidy the release script', limited: false }, { id: 2, role: 'assistant', text: 'Reading the script, then I will split the upload step out.', limited: false }],
        before: null, next: 'a:2:0', more: false, gaps: 0,
      })
      const preferences = path.match(/^\/harnesses\/([^/]+)\/preferences$/)
      if (preferences && method === 'PATCH') {
        const app = apps.find((row) => row.id === preferences[1])
        if (app?.prompt_suggestions == null) return reply(res, { error: 'this App has no suggestions for the next message' }, 400)
        app.prompt_suggestions = body.prompt_suggestions === true
        return reply(res, { prompt_suggestions: app.prompt_suggestions })
      }
      if (path === '/harnesses/updates/check' && method === 'POST') return reply(res, { harnesses: apps })
      if (path === '/acp/harnesses' && (method === 'GET' || method === 'PUT')) {
        if (method === 'PUT') acpApps = body.harnesses
        return reply(res, { harnesses: acpApps })
      }
      const settingsId = path.match(/^\/harnesses\/(opencode|pi|freehand)\/settings$/)?.[1]
      if (settingsId && (method === 'GET' || method === 'PUT')) {
        const view = appSettings[settingsId]
        if (method === 'PUT') {
          view.settings = body.settings
          if (settingsId === 'pi') view.models_config = body.models_config
        }
        return reply(res, view)
      }
      const authId = path.match(/^\/harnesses\/(opencode|pi|freehand)\/provider-auth$/)?.[1]
      if (authId && method === 'POST') {
        const view = appSettings[authId]
        const auth = { accounts: [], api_keys: [], ...view.auth }
        const { action, provider, credential_id: credential } = body
        const keys = auth.api_keys.filter((key) => key.provider !== provider)
        if (action === 'set_api_key') auth.api_keys = [...keys, { name: provider, provider, source: 'saved' }]
        else if (action === 'remove_api_key') auth.api_keys = keys
        else if (action === 'switch_credential') auth.accounts = auth.accounts.map((each) => (each.provider === provider ? { ...each, active: each.id === credential } : each))
        else auth.accounts = auth.accounts.filter((each) => each.id !== credential)
        // OpenCode's keys are in its settings file, which the rest leave as it is.
        if (authId === 'opencode' && action.endsWith('api_key')) {
          const { [provider]: old, ...others } = view.settings.providers ?? {}
          const settings = { ...old?.settings }
          delete settings.apiKey
          if (action === 'set_api_key') settings.apiKey = '__RMA_REDACTED__'
          view.settings = { ...view.settings, providers: { ...others, [provider]: { ...old, settings } } }
        }
        view.auth = auth
        return reply(res, view)
      }
      // The page a sign-in button opens here, in place of the provider's own.
      if (path === '/__preview/signin' && method === 'GET') {
        res.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8', 'Cache-Control': 'no-store' })
        return res.end(SIGN_IN_PAGE)
      }
      if (path === '/__preview/signin' && method === 'POST') return reply(res, { ok: models.answerSignIn(body.allow === true) })
      const answered = models.route(method, path, url.searchParams, body)
      if (answered !== undefined) return reply(res, answered)
      const pluginRoute = scenario === 'models' && path.match(/^\/plugins\/dictation\/(files\/(.+)|settings|enabled)$/)
      if (pluginRoute) {
        const [, action, file] = pluginRoute
        if (file && method === 'GET') {
          if (!DICTATION_FILES.includes(file)) return reply(res, { error: 'No such file in this plugin.' }, 404)
          const bytes = await readFile(new URL(file, DICTATION))
          res.writeHead(200, { 'Content-Type': file.endsWith('.js') ? 'text/javascript' : 'application/json', 'Cache-Control': 'no-store' })
          return res.end(bytes)
        }
        if (action === 'enabled' && method === 'POST') {
          dictation.enabled = body.enabled === true
          return reply(res, await dictationPlugin(dictation.enabled))
        }
        if (action === 'settings') {
          // Null puts a value back to its default. No secret is kept or shown.
          const declared = (await dictationPlugin(true)).contributes.settings ?? []
          const secrets = new Set(declared.filter((s) => s.type === 'secret').map((s) => s.key))
          if (method === 'POST') for (const [key, value] of Object.entries(body.values ?? {})) {
            if (value === null) delete dictation.values[key]
            else dictation.values[key] = secrets.has(key) ? true : value
          }
          const kept = Object.entries(dictation.values)
          return reply(res, {
            values: Object.fromEntries(kept.filter(([key]) => !secrets.has(key))),
            secrets: Object.fromEntries([...secrets].map((key) => [key, dictation.values[key] === true])),
          })
        }
      }
      // Something happening in the background: a chat asks to run a command.
      if (path === '/__preview/approval' && method === 'POST') {
        const chat = sessions.find((row) => row.id === body.chat)
        if (!chat) return reply(res, { error: 'No such preview chat' }, 404)
        askApproval(chat, body.command)
        return reply(res, { ok: true })
      }
      // Somebody signs in on another device: { names: ['iPhone'] }, or a count.
      if (path === '/__preview/join' && method === 'POST') {
        const names = body.names ?? Array.from({ length: body.count ?? 1 }, (_, i) => `Browser ${joined.length + i + 1}`)
        joined.push(...names.map((name) => ({ id: randomUUID(), name, kind: 'web', platform: 'web', app_version: 'web', online: false, last_seen_at: Math.floor(Date.now() / 1000), created_via: 'login' })))
        return reply(res, { ok: true, joined: joined.length })
      }
      if (path === '/__preview/routine' && method === 'POST') return reply(res, startRun(body.bot, body.title ?? 'Morning report'))
      if (path === '/__preview/outage' && method === 'POST') {
        usageOut = body.out === true
        return reply(res, { ok: true })
      }
      if (path === '/__preview/usage' && method === 'POST') {
        usageKind = body.kind ?? 'usage'
        return reply(res, { ok: true })
      }
      if (scenario === 'usage' && path === '/app-usage') {
        const rows = usageAccounts(usageKind)
        return reply(res, { accounts: usageOut ? rows.map((row) => ({ ...row, status: 'offline', checked_at: usageAt })) : rows })
      }
      // An outage keeps what was read before it, as the daemon does.
      if (path === '/app-usage') return reply(res, { accounts: [
        { app: 'codex', plan: 'Plus', credits: 0, windows: [
          { label: '5-hour limit', left: 92, reset: Date.now() + 7200000 },
          { label: 'Weekly', left: 59, reset: Date.now() + 259200000 },
        ] },
        { app: 'codex', id: 'work', label: 'Work', plan: 'Business', credits: 35, windows: [
          { label: '5-hour limit', left: 82, reset: Date.now() + 3600000 },
          { label: 'Weekly', left: 28, reset: Date.now() + 172800000 },
        ] },
        { app: 'claude', plan: 'Pro', windows: [
          { label: '5-hour limit', left: 18, reset: Date.now() + 1800000 },
          { label: 'Weekly', left: 61, reset: Date.now() + 345600000 },
        ] },
        ...(scenario === 'models' ? [{ app: 'claude', id: 'claude-team', label: 'Team', plan: 'Team', status: 'stale', windows: [
          { label: '5-hour limit', left: 74, reset: Date.now() + 5400000 },
          { label: 'Weekly', left: 33, reset: Date.now() + 260000000 },
        ] }] : []),
        { app: 'grok', windows: [{ label: 'Weekly', left: 76 }] },
      ].map((row) => ({ ...row, ...(usageOut ? { status: 'offline', checked_at: usageAt } : { checked_at: (usageAt = Date.now()) }) })) })
      // The workspace's revision stream: a tick for each change to the chat list,
      // so the console asks again at once, as it does with the daemon.
      if (path === '/stream') {
        res.writeHead(200, { 'Content-Type': 'text/event-stream', 'Cache-Control': 'no-cache' })
        res.write(`data: {"rev":${revision}}\n\n`)
        streams.set('workspace', (streams.get('workspace') ?? new Set()).add(res))
        res.on('close', () => streams.get('workspace')?.delete(res))
        return
      }
      if (path === '/__preview/search' && method === 'POST') {
        mockSearch.set(body)
        return reply(res, { ok: true })
      }
      if (path === '/search' && method === 'GET') {
        const { body: answer, status } = await mockSearch.answer(url.searchParams)
        return reply(res, answer, status)
      }
      if (['showcase', 'bots', 'bot-events', 'first-bot', 'search'].includes(scenario)) {
        const answer = mockBots.handle(method, path, body)
        if (answer) return reply(res, answer.body, answer.status)
      }
      // A synced chat's log and the list of them, as the web console reads both.
      if (path === '/sync/summary') {
        cloud.asked.summary += 1
        return reply(res, { v: 1, tombstones: [], sessions: sessions.filter((chat) => (chat.machine ?? DEVICE) === device).map((chat) => {
          const { attention, attention_head } = sessionIndexRow(chat)
          return {
            id: chat.id, executor: device, head: (chat.events.at(-1)?.seq ?? 0) + 1, created_at: chat.created_at, updated_at: chat.updated_at,
            last_prompt_at: chat.last_prompt_at, bot_id: chat.bot_id,
            ...(cloud.older ? {} : { harness: chat.harness, title: chat.title ?? undefined, workspace: chat.workspace ?? undefined, status: chat.status,
              parent: chat.parent, started_by: chat.started_by, rule_id: chat.rule_id, brief_mode: chat.brief_mode,
              participant_bot_ids: chat.participant_bot_ids, moved_to: chat.moved_to, attention: attention ?? null, attention_head }),
          }
        }) })
      }
      const log = path.match(/^\/sync\/sessions\/([^/]+)\/events$/)?.[1]
      if (log) {
        const chat = sessions.find((row) => row.id === log)
        if (!chat) return reply(res, { error: 'No such preview chat' }, 404)
        const { events, ...row } = chat
        const from = Number(url.searchParams.get('from')) || 0
        cloud.asked.logs += 1
        if (cloud.delay) await new Promise((resolve) => { setTimeout(resolve, cloud.delay) })
        const created = { v: 1, seq: 0, session_id: chat.id, at: chat.created_at, type: 'session.created', session: { ...row, executor: device, status: 'idle' } }
        const all = [created, ...events.map((event) => ({ v: 1, session_id: chat.id, ...event }))]
        return reply(res, { events: all.filter((event) => event.seq >= from), head: (events.at(-1)?.seq ?? 0) + 1 })
      }
      // The account the web console signs in to, with this computer in it.
      if (path === '/devices') return reply(res, {
        account: { id: 'preview-account', name: 'Alex', email: 'alex@example.test' },
        devices: [...(scenario === 'machines' ? mockMachines.devices() : computers()), ...joined],
      })
      if (path === '/oauth/userinfo') return reply(res, { sub: 'preview-account', email: 'alex@example.test' })
      if (path === '/sessions' && method === 'GET') return reply(res, sessions.map((chat) => fromPhone(req) ? { ...sessionIndexRow(chat), executor: chat.machine ?? DEVICE } : sessionIndexRow(chat)))
      if (['/sessions', '/sessions/with-app-account'].includes(path) && method === 'POST') {
        // No source takes the App's default; "app" is always the App's own.
        const source = body.app_account_id ? { endpoint_id: null, model: body.model }
          : models.bind(body.harness, body.endpoint_id, body.model, { useDefault: true })
        const chat = session(randomUUID(), null, body.harness, body.workspace || (body.bot_id ? `/preview/bots/${body.bot_id}` : '/preview/rma'))
        chat.machine = device
        if (body.bot_id) chat.bot_id = body.bot_id
        if (body.participant_bot_ids?.length) chat.participant_bot_ids = body.participant_bot_ids
        Object.assign(chat, { effort: body.effort, permission_mode: body.permission_mode ?? 'default', fast: body.fast === true, model: source.model })
        if (source.endpoint_id) chat.endpoint_id = source.endpoint_id
        if (body.app_account_id) chat.app_account_id = body.app_account_id
        sessions.unshift(chat)
        return reply(res, chat)
      }
      if (path === '/recap/history' && method === 'GET') {
        const since = Number(url.searchParams.get('since')) || 0
        // Give the real Metrics view a loading frame to exercise in preview.
        const timer = setTimeout(() => reply(res, {
          turns: recap.turns.filter((t) => t.start >= since),
          decisions: recap.decisions.filter((d) => d.date >= since),
          prefs: recap.prefs,
        }), 500)
        res.once('close', () => clearTimeout(timer))
        return
      }
      if (path === '/recap/prefs' && method === 'PUT') {
        if (typeof body.enabled === 'boolean') recap.prefs.enabled = body.enabled
        return reply(res, recap.prefs)
      }
      if (path === '/recap/history' && method === 'DELETE') {
        recap.turns = []
        recap.decisions = []
        res.writeHead(204)
        return res.end()
      }
      const machineAnswer = machineMcp.handle(method, path, url.searchParams, body)
      if (machineAnswer) return reply(res, machineAnswer.body, machineAnswer.status)
      const connectedAnswer = connectedApps.handle(method, path, body)
      if (connectedAnswer) return reply(res, connectedAnswer.body, connectedAnswer.status)
      const github = await githubAnswer(method, path, url.searchParams, body)
      if (github) return reply(res, github.body, github.status)
      const git = gitAnswer(method, path, url.searchParams, body)
      if (git) return reply(res, git.body, git.status)
      const elsewhere = scenario === 'machines' && device !== DEVICE ? machineProjects[device] ??= [] : null
      if (elsewhere && path === '/projects') {
        if (method === 'GET') return reply(res, elsewhere)
        elsewhere.push({ id: randomUUID(), folders: body.folders ?? [] })
        return reply(res, elsewhere.at(-1))
      }
      if (elsewhere && path.startsWith('/projects/') && method === 'DELETE') {
        machineProjects[device] = elsewhere.filter((p) => p.id !== path.split('/')[2])
        return reply(res, { ok: true })
      }
      if (path === '/projects' && method === 'GET') return reply(res, projects)
      if (path === '/projects' && method === 'POST') {
        const project = { id: randomUUID(), name: body.folders?.[0]?.split('/').at(-1) || 'Project', folders: body.folders ?? [] }
        projects.push(project)
        return reply(res, project)
      }
      if (path.startsWith('/projects/') && method === 'DELETE') {
        projects = projects.filter(p => p.id !== path.split('/')[2])
        return reply(res, { ok: true })
      }
      if (path === '/machines') return reply(res, [{
        machine: { id: 'preview-desktop', name: 'Preview desktop', platform: 'windows', status: 'online', this_machine: true },
        harnesses: apps, sessions: [], presence: [], installable: [],
      }])
      if (path === '/cloud' && fromPhone(req) && scenario !== 'empty') return reply(res, {
        state: 'online', error: null, sign_in_revision: 0, sign_in_pending: false, device: PHONE,
        account: { id: 'preview-account', name: 'Alex', email: 'alex@example.test' },
      })
      if (path === '/cloud/devices' && fromPhone(req) && scenario !== 'empty') return reply(res, { devices: [...computers(), PHONE, ...joined] })
      if (path === '/cloud') return reply(res, scenario === 'cloud'
        ? { state: 'online', error: null, sign_in_revision: 0, sign_in_pending: false, device: { id: 'preview-desktop', name: 'Preview desktop', kind: 'machine' }, account: { id: 'preview-account', name: 'Alex', email: 'alex@example.test' } }
        : { state: cloudSigningIn ? 'signing_in' : 'signed_out' })
      if (path === '/cloud/signin' && method === 'POST') {
        cloudSigningIn = true
        return reply(res, { authorize_url: 'https://auth.example.test/authorize?state=preview', opened: false })
      }
      if (path === '/cloud/signin/cancel' && method === 'POST') {
        cloudSigningIn = false
        return reply(res, { ok: true })
      }
      if (path === '/cloud/shared-chats/ask' && method === 'POST') {
        const answer = await sharedChats.ask(body)
        return reply(res, answer.body, answer.status)
      }
      if (path === '/cloud/shared-chats/act' && method === 'POST') {
        const answer = sharedChats.act(body)
        return reply(res, answer.body, answer.status)
      }
      if (path === '/sessions/from-shared' && method === 'POST') {
        const chat = session(randomUUID(), body.title, body.harness, null)
        chat.machine = device
        Object.assign(chat, { status: 'stopped', carry_transcript: body.messages.length + 1, model: body.model, effort: body.effort, permission_mode: body.permission_mode ?? 'default',
          events: body.messages.map(({ role, text }, at) => ({ type: 'message.added', seq: at + 1, at: Date.now(), message: { id: `shared-${at}`, role, turn: at, text } })) })
        addEvent(chat, { type: 'note.added', text: body.from ? `Continued from a chat ${body.from} shared with your team.` : 'Continued from a chat shared with your team.' })
        sessions.unshift(chat)
        const { events: _history, ...made } = chat
        return reply(res, made, 201)
      }
      if (scenario === 'cloud' && path.startsWith('/cloud/teams')) {
        const [first, second, third] = path.slice('/cloud/teams'.length).split('/').filter(Boolean).map(decodeURIComponent)
        const now = Date.now() / 1000
        const refuse = (status, code, message) => reply(res, webTeams ? { error: code, message } : { error: message, code }, status)
        const roleIn = (team) => team.members.find(({ account_id }) => account_id === previewSelf.account_id)?.role ?? null
        const owners = (team) => team.members.filter(({ role }) => role === 'owner').length
        const manages = (actor, target) => actor === 'owner' || (actor === 'admin' && ['member', 'viewer'].includes(target))
        const summary = (team) => ({ id: team.id, name: team.name, role: roleIn(team), member_count: team.members.length, shared_at: sharedChats.sharedAt(team.id) })
        const joined = () => teams.filter(roleIn)
        const offerFor = (team) => team.invites.find(({ email }) => email === previewSelf.email)
        const join = (team, role) => {
          team.members.push({ ...previewSelf, role, joined_at: now })
          team.invites = team.invites.filter(({ email }) => email !== previewSelf.email)
          return reply(res, summary(team))
        }
        if (!first && method === 'GET') {
          const waiting = teams.filter((team) => !roleIn(team))
          return reply(res, {
            email: previewSelf.email, email_verified: !proof.asked,
            teams: joined().map(summary),
            invites: waiting.filter(offerFor).map((team) => {
              const offer = offerFor(team)
              return { id: offer.id, team_id: team.id, team_name: team.name, role: offer.role, expires_at: offer.expires_at, member_count: team.members.length, invited_by: 'ola@example.test' }
            }),
            joinable: waiting.filter((team) => team.domain === 'example.test' && !offerFor(team))
              .map((team) => ({ id: team.id, name: team.name, role: team.join_role, member_count: team.members.length, domain: team.domain })),
          })
        }
        // Any six digits prove the email here.
        if (first === 'email' && method === 'POST') {
          if (!second) return reply(res, { email: previewSelf.email, verified: false, retry_after: 60 }, 202)
          if (!/^[0-9]{6}$/.test(body.code ?? '')) return refuse(400, 'invalid_code', 'That code is not right or has expired.')
          proof.asked = false
          return reply(res, { verified: true })
        }
        if (!first && method === 'POST') {
          const team = previewTeam(randomUUID(), body.name, previewSelf, 'owner', [])
          teams.push(team)
          return reply(res, { id: team.id, name: team.name, role: 'owner' })
        }
        // PREVIEW-JOIN joins a sample team once; any other code is refused.
        if (first === 'invites' && second === 'accept' && method === 'POST') {
          if (body.invite_id) {
            const team = teams.find((entry) => !roleIn(entry) && offerFor(entry)?.id === body.invite_id)
            return team ? join(team, offerFor(team).role) : refuse(404, 'invalid_invite', 'This invitation was used, expired, or belongs to a different account.')
          }
          if (body.team_id) {
            const team = teams.find((entry) => entry.id === body.team_id && !roleIn(entry) && entry.domain === 'example.test')
            return team ? join(team, team.join_role) : refuse(404, 'team_not_found', 'This team is not available to you.')
          }
          if (body.code !== 'PREVIEW-JOIN' || teams.some(({ id }) => id === 'ops')) return refuse(404, 'invalid_invite', 'This invitation was used, expired, or belongs to a different account.')
          const team = previewTeam('ops', 'Ops', null, null, [['preview-lee', 'lee@example.test', 'owner']])
          teams.push(team)
          return join(team, 'member')
        }
        const team = teams.find(({ id }) => id === first)
        const own = team && roleIn(team)
        if (!own) return refuse(404, 'team_not_found', 'This team is not available to you.')
        const editor = own === 'owner' || own === 'admin'
        const forbidden = () => refuse(403, 'forbidden', 'Your role cannot make this change.')
        if (second === 'shares') {
          const rows = sharedChats.listed(team.id, own)
          if (!third && method === 'GET') return reply(res, { shares: rows })
          const row = rows.find(({ id }) => id === third)
          if (!row) return refuse(404, 'share_not_found', 'This chat is not shared any more.')
          // The web page seals its questions, and nothing here can open them.
          if (method === 'POST') return refuse(503, 'share_offline', 'The computer that runs this chat is offline.')
          if (!row.can_stop) return forbidden()
          sharedChats.stop(third)
          return reply(res, null, 204)
        }
        const removeMember = (id) => {
          const row = team.members.find(({ account_id }) => account_id === id)
          if (!row) return 'not_found'
          if (row.role === 'owner' && owners(team) <= 1) return 'last_owner'
          if (id !== previewSelf.account_id && !manages(own, row.role)) return 'forbidden'
          team.members = team.members.filter((entry) => entry !== row)
          return null
        }
        const changeRole = (id, next) => {
          const row = team.members.find(({ account_id }) => account_id === id)
          if (!row) return 'not_found'
          if (!manages(own, row.role) || !manages(own, next)) return 'forbidden'
          if (row.role === 'owner' && next !== 'owner' && owners(team) <= 1) return 'last_owner'
          row.role = next
          return null
        }
        const refusal = {
          last_owner: [409, 'A team needs at least one owner. Make someone else an owner first.'],
          forbidden: [403, 'Your role cannot make this change.'],
          not_found: [404, 'This person is no longer on the team.'],
        }
        if (!second && method === 'GET') {
          return reply(res, {
            id: team.id, name: team.name, role: own, domain: team.domain, join_role: team.join_role,
            member_count: team.members.length, members: team.members, apps: team.apps,
            ...(editor ? { invites: team.invites, expired_invites: team.expired, link: team.link } : {}),
          })
        }
        if (!second && method === 'PATCH') {
          if (!editor || ('domain' in body && own !== 'owner')) return forbidden()
          if (typeof body.name === 'string') team.name = body.name
          if ('domain' in body) {
            team.domain = body.domain || null
            if (body.join_role) team.join_role = body.join_role
          }
          return reply(res, { id: team.id, name: team.name, role: own, domain: team.domain, join_role: team.join_role })
        }
        if (!second && method === 'DELETE') {
          if (own !== 'owner') return forbidden()
          teams = teams.filter((entry) => entry !== team)
          return reply(res, null, 204)
        }
        if (second === 'invites' && !third && method === 'POST') {
          if (!manages(own, body.role) || body.role === 'owner') return forbidden()
          const batch = Array.isArray(body.emails)
          // The same limits as the Cloud: 200 addresses per request, 500 pending.
          if (batch && body.emails.length > 200) return refuse(400, 'batch_too_large', 'Invite up to 200 people at a time.')
          // Sending an address that already has an invite replaces it, so it does not count twice.
          const asked = new Set((batch ? body.emails : [body.email]).map((raw) => String(raw ?? '').trim().toLowerCase()))
          const replacing = team.invites.filter((invite) => asked.has(invite.email)).length
          if (team.invites.length - replacing + asked.size > 500) return refuse(429, 'team_limit', 'This team has reached its limit.')
          const created = []
          const skipped = []
          const seen = new Set()
          for (const raw of batch ? body.emails : [body.email]) {
            const email = String(raw ?? '').trim().toLowerCase()
            if (!/^[^@\s]+@[^@\s]+\.[^@\s]+$/.test(email)) { skipped.push({ email: String(raw ?? '').trim(), reason: 'invalid_email' }); continue }
            if (seen.has(email)) continue
            seen.add(email)
            if (team.members.some((member) => member.email === email)) { skipped.push({ email, reason: 'already_member' }); continue }
            // An address invited again keeps its invitation, as on the Cloud.
            const id = [...team.invites, ...team.expired].find((invite) => invite.email === email)?.id ?? randomUUID()
            team.invites = team.invites.filter((invite) => invite.email !== email)
            team.expired = team.expired.filter((invite) => invite.email !== email)
            const invite = { id, email, role: body.role, expires_at: now + 7 * DAY, mail: 'queued', mailed_at: null, invited_by: previewSelf.email }
            setTimeout(() => Object.assign(invite, { mail: 'sent', mailed_at: Date.now() / 1000 }), 1500).unref()
            team.invites.push(invite)
            const code = 'ori_preview' + id.replace(/-/g, '')
            created.push({ ...invite, code, url: 'https://rma.sh/join#' + code })
          }
          if (!batch && !created.length) return refuse(409, skipped[0]?.reason ?? 'invalid_email', 'That person is already on the team.')
          return reply(res, batch ? { invites: created, skipped } : created[0], 201)
        }
        if (second === 'invites' && third && method === 'DELETE') {
          if (!editor) return forbidden()
          team.invites = team.invites.filter(({ id }) => id !== third)
          team.expired = team.expired.filter(({ id }) => id !== third)
          return reply(res, null, 204)
        }
        if (second === 'invites' && third && method === 'POST' && path.endsWith('/resend')) {
          if (!editor) return forbidden()
          const invite = [...team.invites, ...team.expired].find(({ id }) => id === third)
          if (!invite) return refuse(404, 'invalid_invite', 'This invitation is no longer there.')
          team.expired = team.expired.filter((row) => row !== invite)
          if (!team.invites.includes(invite)) team.invites.push(invite)
          Object.assign(invite, { expires_at: now + 7 * DAY }, body.mail === false ? {} : { mail: 'sent', mailed_at: now })
          const code = 'ori_preview' + invite.id.replace(/-/g, '')
          return reply(res, { ...invite, code, url: 'https://rma.sh/join#' + code })
        }
        if (second === 'link' && (method === 'PUT' || method === 'DELETE')) {
          if (!editor) return forbidden()
          team.link = method === 'DELETE' ? null
            : { role: body.role, url: team.link && !body.reset ? team.link.url : 'https://rma.sh/join#orl_' + randomUUID().replace(/-/g, '') }
          return reply(res, team.link, team.link ? 200 : 204)
        }
        if (second === 'members' && !third && method === 'PATCH') {
          if (!editor) return forbidden()
          const total = (body.account_ids ?? []).length + (body.invite_ids ?? []).length
          if (total === 0 || total > 500) return refuse(400, 'invalid_batch', 'Select between 1 and 500 people.')
          const changed = []
          const skipped = []
          for (const id of body.account_ids ?? []) {
            const reason = body.remove ? (id === previewSelf.account_id ? 'forbidden' : removeMember(id)) : changeRole(id, body.role)
            if (reason) skipped.push({ id, reason })
            else changed.push(id)
          }
          for (const id of body.invite_ids ?? []) {
            if (!body.remove) { skipped.push({ id, reason: 'invalid_invite' }); continue }
            team.invites = team.invites.filter((invite) => invite.id !== id)
            team.expired = team.expired.filter((invite) => invite.id !== id)
            changed.push(id)
          }
          return reply(res, { changed, skipped })
        }
        if (second === 'members' && third && method === 'DELETE') {
          const reason = removeMember(third)
          if (reason) return refuse(refusal[reason][0], reason, refusal[reason][1])
          return reply(res, null, 204)
        }
        if (second === 'members' && third && method === 'PATCH') {
          const reason = changeRole(third, body.role)
          if (reason) return refuse(refusal[reason][0], reason, refusal[reason][1])
          return reply(res, { account_id: third, role: body.role })
        }
        if (second === 'apps' && third && method === 'PUT') {
          if (!editor) return forbidden()
          const guide = { app: third, method: body.method, note: body.note ?? '', url: body.url || null, recommended: body.recommended !== false, updated_at: now }
          team.apps = [...team.apps.filter(({ app }) => app !== third), guide]
          return reply(res, guide)
        }
        if (second === 'apps' && third && method === 'DELETE') {
          if (!editor) return forbidden()
          team.apps = team.apps.filter(({ app }) => app !== third)
          return reply(res, null, 204)
        }
        return refuse(404, 'refused', 'Unknown Teams action.')
      }
      if (path === '/cloud/devices') return reply(res, { devices: scenario === 'cloud' ? [
        { id: 'preview-desktop', name: 'Preview desktop', kind: 'machine', platform: 'windows', app_version: '0.6.14', online: true },
        { id: 'preview-phone', name: 'Xiaomi M2102J20SG', kind: 'phone', platform: 'android', app_version: '0.4.0', online: false },
        ...joined,
      ] : [] })
      if (path === '/plugins') return reply(res, { builtin: apps, installed: scenario === 'models' ? [await dictationPlugin(dictation.enabled)] : scenario === 'team' ? [{
        id: 'preview-dictation', name: 'dictation', enabled: true, runtime: 'js', entry: 'index.html', version: '1.0.0',
        contributes: { composer_inputs: [{ id: 'mic', label: 'Dictate', icon: 'microphone' }] },
      }] : [], found: [], global_pending: [] })
      if (['/marketplaces', '/mcp-servers'].includes(path)) return reply(res, [])
      if (path === '/marketplaces/catalog') return reply(res, { entries: [], errors: [] })
      const rules = mockRules.handle(method, path, body)
      if (rules) return reply(res, rules.body, rules.status)
      const limits = mockLimits.handle(method, path, body)
      if (limits) return reply(res, limits.body, limits.status)
      if (/^\/harnesses\/[^/]+\/models$/.test(path)) {
        const id = path.split('/')[2]
        if (scenario === 'models' && sampleModels[id]) return reply(res, sampleModels[id].map(([model, display_name, more], i) => ({
          model, display_name, is_default: i === 0, reasoning_efforts: ['low', 'medium', 'high'], ...more,
        })))
        const name = apps.find(h => h.id === id)?.name ?? id
        return reply(res, [
          { model: `${id}-sample`, display_name: `${name} sample model`, is_default: true, reasoning_efforts: ['low', 'medium', 'high'] },
          { model: `${id}-alternate`, display_name: `${name} alternate model` },
          ...(id === 'claude' ? [{ model: 'claude-sonnet-5-6', display_name: 'Sonnet 5.6', reasoning_efforts: ['low', 'medium', 'high'] }] : []),
        ])
      }
      if (path === '/commands') {
        const asked = sessions.find((s) => s.id === url.searchParams.get('session'))
        return reply(res, { commands: sampleCommands(asked?.harness ?? url.searchParams.get('harness')), agents: [] })
      }
      if (method === 'GET' && replies.handle(path, res)) return
      const tasks = mockTasks.handle(method, path, url, body)
      if (tasks) return reply(res, tasks.body, tasks.status)
      if (path === '/files') return reply(res, { entries: ['README.md', 'src/App.jsx', 'src/sidebar.css'].filter(p => p.toLowerCase().includes((url.searchParams.get('q') ?? '').toLowerCase())).map(path => ({ path, kind: 'file' })) })
      if (path === '/fs/dirs') return reply(res, { path: url.searchParams.get('path') || '/preview', home: '/preview', parent: '/', dirs: projects.map(p => ({ name: p.name, path: p.folders[0] })) })
      if (path === '/agents/settings') {
        if (method === 'POST') {
          const { machines, ...rest } = body
          Object.assign(agentSettings, rest)
          for (const [id, said] of Object.entries(machines ?? {})) {
            if (said === null) delete agentSettings.machines[id]
            else agentSettings.machines[id] = said
          }
        }
        return reply(res, agentSettings)
      }
      const pairingSnapshot = () => {
        if (pairingInvite && Date.now() >= pairingInvite.expires_at) pairingInvite = null
        return {
          phones: pairedPhones,
          invite_active: Boolean(pairingInvite),
          relay_online: pairedPhones.length > 0 || Boolean(pairingInvite),
        }
      }
      if (path === '/pairing/phones' && method === 'GET') return reply(res, pairingSnapshot())
      if (path === '/pairing/workspace-code' && method === 'POST') {
        pairingInvite = {
          url: `https://rma.moreweb.space/v1/openremote/g/${randomUUID().slice(0, 8)}#preview-secret`,
          expires_at: Date.now() + 5 * 60_000,
        }
        return reply(res, { ...pairingSnapshot(), ...pairingInvite })
      }
      if (path === '/pairing/cancel' && method === 'POST') {
        pairingInvite = null
        return reply(res, pairingSnapshot())
      }
      const revokeMatch = path.match(/^\/pairing\/phones\/([^/]+)\/revoke$/)
      if (revokeMatch && method === 'POST') {
        const id = decodeURIComponent(revokeMatch[1])
        if (!pairedPhones.some((p) => p.id === id)) return reply(res, { error: 'That phone is not paired with this computer.' }, 404)
        pairedPhones = pairedPhones.filter((p) => p.id !== id)
        return reply(res, pairingSnapshot())
      }
      if (path === '/__preview/pair-complete' && method === 'POST') {
        pairingInvite = null
        pairedPhones = [
          { id: `guest-${randomUUID().slice(0, 6)}`, name: body.name || 'Phone browser', paired_at: Date.now() },
          ...pairedPhones,
        ]
        return reply(res, pairingSnapshot())
      }
      const decisionId = path.match(/^\/decisions\/([^/]+)\/answer$/)?.[1]
      if (decisionId && method === 'POST' && ['questions', 'attention', 'showcase', 'team', 'bots', 'bot-events', 'automations', 'machines'].includes(scenario)) {
        const chat = sessions.find(s => s.status === 'waiting' && pendingDecisions(s).some(d => d.id === decisionId))
        if (!chat) return reply(res, { error: 'The request is no longer pending.' }, 409)
        const machine = pendingDecisions(chat).find(d => d.id === decisionId).harness_request.openremote_machine
        if (machine) agentSettings.machines[machine.id] = body.choice === 'allow'
        addEvent(chat, { type: 'decision.responded', decision_id: decisionId, choice: body.choice, reply: body.reply })
        if (pendingDecisions(chat).length) return reply(res, { ok: true })
        status(chat, 'running')
        addEvent(chat, { type: 'message.added', message: { id: randomUUID(), role: 'assistant', text: 'I received your answer.' } })
        status(chat, 'idle')
        return reply(res, { ok: true })
      }
      const match = path.match(/^\/sessions\/([^/]+)(?:\/(.*))?$/)
      if (match) {
        const id = match[1]
        // Naming an account has its own route, which older daemons do not have.
        const named = match[2]?.match(/^(app|next-app)\/with-app-account$/)
        const action = named?.[1] ?? match[2]
        if (named && !body.app_account_id) return reply(res, { error: 'choose an App account' }, 400)
        // A machine answers for its own chats only.
        const other = scenario === 'machines' && device !== DEVICE && url.pathname.startsWith('/devices/') ? device : null
        const chat = sessions.find(s => s.id === id && (!other || s.machine === other))
        if (!chat) return reply(res, { error: 'No such preview chat' }, 404)
        if (['move', 'move/look', 'move/stay'].includes(action)) {
          const answer = await mockMoves.answer({ method, chat, action, body, machine: device })
          return reply(res, answer.body, answer.status)
        }
        if (action === 'share') {
          if (method === 'GET') return reply(res, { share: sharedChats.view(sharedChats.of(id)) })
          if (method === 'DELETE') {
            const row = sharedChats.of(id)
            if (row) sharedChats.stop(row.id)
            return reply(res, null, 204)
          }
          const team = teams.find((entry) => entry.id === body.team_id)
          if (!team) return reply(res, { error: 'This team is not available to you.', code: 'team_not_found' }, 404)
          return reply(res, { share: sharedChats.view(sharedChats.share(chat, team, body.hands)) }, 201)
        }
        if (action === 'context') {
          if (chat.harness !== 'claude' || chat.status === 'stopped') return reply(res, null)
          if (method === 'POST') autoCompact = body.auto_compact ?? null
          const window = autoCompact ?? 1_000_000
          const texts = chat.events.map((event) => event.payload?.text ?? event.payload?.message?.text ?? event.text ?? event.message?.text ?? '')
          const last = texts.findLast((text) => /^demo context \d+|^This session was compacted/.test(text)) ?? ''
          const filled = Number(/^demo context (\d+)/.exec(last)?.[1] ?? 0) * window / 100
          const rest = 19_000 + 8300 + 6700 + 6600 + 3500 + 1800
          const talk = filled ? Math.max(0, filled - rest) : last ? 4100 : 87_200
          const part = (id, name, tokens, kind = 'used', items = []) => ({ id, name, tokens, kind, items })
          const some = (names, tokens) => names.map((name, i) => ({ name, tokens: Math.round(tokens / (i + 2)) }))
          return reply(res, { used: rest + talk, window, auto_compact: { enabled: true, chosen: autoCompact, can_change: true }, parts: [
            part('system_prompt', 'System prompt', 3500),
            part('system_tools', 'System tools', 19_000),
            part('mcp_tools', 'MCP tools', 6700, 'used', [{ name: 'rma', tokens: 4200, count: 5 }, { name: 'browser-mcp', tokens: 2500, count: 2 }]),
            part('mcp_instructions', 'MCP server instructions', 6600, 'used', some(['claude-artifacts', 'browser-mcp', 'docs'], 6600)),
            part('memory_files', 'Memory files', 1800, 'used', [{ name: 'rma/CLAUDE.md', tokens: 1800 }]),
            part('skills', 'Skills', 8300, 'used', some(['frontend-design', 'code-review', 'dataviz', 'docs', 'pdf', 'slides', 'sheets', 'research', 'security-review', 'schedule', 'loop'], 3000)),
            part('messages', 'Messages', talk, 'used', some(['Tool results', 'Replies', 'Tool calls', 'Your messages'], talk)),
            part('mcp_tools_deferred', 'MCP tools (deferred)', 167_200, 'deferred', [{ name: 'claude-artifacts', tokens: 88_000, count: 41 }, { name: 'browser-mcp', tokens: 79_200, count: 44 }]),
            part('system_tools_deferred', 'System tools (deferred)', 20_400, 'deferred'),
            part('autocompact_buffer', 'Autocompact buffer', 33_000, 'buffer'),
            part('free_space', 'Free space', Math.max(0, window - rest - talk - 33_000), 'free'),
          ] })
        }
        if (action === 'added-context') {
          const compacted = chat.events.some((event) => /^This session was compacted/.test(event.payload?.text ?? event.text ?? ''))
          return reply(res, { tool_list: 5200, conversation: { tool_results: compacted ? 0 : 27_400, parts: compacted ? [] : [
            { part: 'browser_tabs', chars: 3100 }, { part: 'plugin_context', chars: 2300 }, { part: 'origin_line', chars: 420 },
          ] } })
        }
        if (action === 'events') {
          res.writeHead(200, { 'Content-Type': 'text/event-stream', 'Cache-Control': 'no-cache', Connection: 'keep-alive' })
          res.write(': mock preview\n\n')
          const after = Number(url.searchParams.get('after') ?? 0)
          for (const e of chat.events.filter(e => e.seq > after)) res.write(frame(e))
          const clients = streams.get(id) ?? new Set()
          clients.add(res)
          streams.set(id, clients)
          const heartbeat = setInterval(() => res.write(': keepalive\n\n'), 10000)
          res.on('close', () => { clearInterval(heartbeat); clients.delete(res) })
          return
        }
        if (!action && method === 'DELETE') { sessions = sessions.filter(s => s.id !== id); return reply(res, { ok: true }) }
        if (!action) return reply(res, chat)
        if (action === 'app' && method === 'POST') {
          if (chat.harness !== body.expected_harness || ['working', 'waiting'].includes(chat.status)) {
            return reply(res, { error: 'The chat is not ready to switch Apps.' }, 409)
          }
          const app = apps.find(row => row.id === body.harness)
          if (!app) return reply(res, { error: 'That App is not available.' }, 409)
          if (body.app_account_id && !models.hasAccount(app.id, body.app_account_id)) return refuseAccount(res)
          if (body.app_account_id) chat.app_account_id = body.app_account_id
          else delete chat.app_account_id
          const from = apps.find(row => row.id === chat.harness)?.name ?? chat.harness
          delete chat.endpoint_id
          Object.assign(chat, { harness: app.id, status: 'stopped', model: null, effort: null,
            fast: false, harness_session_ref: null, carry_transcript: chat.events.length + 1,
            queue_paused: Boolean(chat.queue.length) })
          const { events: _history, ...session } = chat
          addEvent(chat, { type: 'session.updated', session })
          addEvent(chat, { type: 'note.added', text: `Switched from ${from} to ${app.name}. Your next message starts a fresh App session with earlier messages as context.` })
          return reply(res, { status: 'completed', result: { ...session, updated_at: chat.updated_at } })
        }
        if (action === 'next-app' && method === 'POST') {
          if (body.harness && !apps.some(row => row.id === body.harness)) return reply(res, { error: 'That App is not available.' }, 409)
          if (body.app_account_id && !models.hasAccount(body.harness, body.app_account_id)) return refuseAccount(res)
          if (body.harness && (body.harness !== chat.harness || body.model)) chat.next_app = { harness: body.harness, endpoint_id: body.endpoint_id, model: body.model, app_account_id: body.app_account_id }
          else delete chat.next_app
          tellSession(chat)
          moveToNextApp(chat)
          const { events: _history, ...session } = chat
          return reply(res, { status: 'completed', result: session })
        }
        // Source and model move together. A chat at work waits or is stopped first.
        if (action === 'endpoint' && method === 'POST') {
          if (['running', 'working', 'waiting'].includes(chat.status)) {
            return reply(res, { error: 'Wait for this reply to finish, or stop it, before changing the model source.' }, 409)
          }
          const source = models.bind(chat.harness, body.endpoint_id, body.model)
          if (source.endpoint_id) chat.endpoint_id = source.endpoint_id
          else delete chat.endpoint_id
          chat.model = source.model
          const { events: _history, ...session } = chat
          addEvent(chat, { type: 'session.updated', session })
          return reply(res, { ...session, updated_at: chat.updated_at })
        }
        if (action === 'history') return reply(res, { events: chat.events.slice(-(Number(url.searchParams.get('limit')) || 200)), has_more: false })
        if (action === 'decisions') return reply(res, chat.status === 'waiting'
          ? pendingDecisions(chat) : [])
        const dismissQuestions = action === 'steer' && body.dismiss_questions === true
        if (dismissQuestions) {
          const decisions = pendingDecisions(chat)
          if (decisions.some(d => d.kind !== 'question')) {
            return reply(res, { error: 'Respond to the pending approval before sending now.' }, 409)
          }
          for (const decision of decisions) {
            addEvent(chat, { type: 'decision.retired', decision_id: decision.id, by: 'person' })
          }
        }
        if (!dismissQuestions && chat.status === 'waiting' && ['prompts', 'steer'].includes(action)) {
          return reply(res, { error: 'The App is waiting for an answer. Queue your message to send it after the current reply.' }, 409)
        }
        // A source that is off, failing or gone stops the turn and says so; the
        // chat is never moved to the App's own models by itself.
        if (['prompts', 'steer', 'queue'].includes(action) && method === 'POST') {
          const why = models.blocked(chat)
          if (why) return reply(res, { error: why }, 409)
        }
        if (action === 'queue' && method === 'POST') {
          chat.last_prompt_at = Date.now()
          chat.queue.push({ id: randomUUID(), text: body.text, at: chat.last_prompt_at })
          addEvent(chat, { type: 'queue.changed', queue: chat.queue, paused: false })
          return reply(res, chat)
        }
        const remove = action.match(/^queue\/([^/]+)\/remove$/)
        if (remove && method === 'POST') {
          if (!chat.queue.some((item) => item.id === remove[1])) return reply(res, { error: 'No such queued message' }, 404)
          chat.queue = chat.queue.filter((item) => item.id !== remove[1])
          addEvent(chat, { type: 'queue.changed', queue: chat.queue, paused: false })
          return reply(res, chat)
        }
        if (action === 'fork' && method === 'POST') {
          const at = chat.events.findIndex((event) => event.type === 'message.added' && event.message.id === body.before_message_id)
          if (at < 0) return reply(res, { error: 'That message is not in this chat.' }, 404)
          const { events, queue: _queue, parent: _parent, ...kept } = chat
          const said = events.slice(0, body.exclusive === false ? at + 1 : at).filter((event) => event.type === 'message.added')
          const fork = { ...kept, id: randomUUID(), title: `${chat.title} (fork)`, status: 'stopped', queue: [],
            harness_session_ref: null, carry_transcript: said.length + 1, created_at: Date.now(), updated_at: Date.now(),
            events: said.map((event, index) => ({ ...event, seq: index + 1 })) }
          sessions.unshift(fork)
          const { events: _history, ...session } = fork
          return reply(res, { session, source_session_id: chat.id, before_message_id: body.before_message_id,
            exclusive: body.exclusive !== false, copied_messages: said.length }, 201)
        }
        if (action === 'title') chat.title = body.title
        else if (action === 'settings') {
          Object.assign(chat, { model: body.model ?? chat.model, effort: body.effort ?? chat.effort, permission_mode: body.permission_mode ?? chat.permission_mode, fast: body.fast ?? chat.fast })
          const { events: _history, ...session } = chat
          addEvent(chat, { type: 'session.updated', session })
        }
        else if (['stop', 'interrupt'].includes(action)) {
          if (action === 'stop') mockTasks.forget(chat.id)
          status(chat, action === 'stop' ? 'stopped' : 'idle')
        }
        else if (action === 'resume') status(chat, 'idle')
        else if (action === 'prompts' || action === 'steer') {
          chat.title ||= body.text?.split('\n')[0]?.slice(0, 44) || 'New chat'
          chat.last_prompt_at = Date.now()
          addEvent(chat, { type: 'message.added', message: { id: randomUUID(), role: 'user', text: body.text || '', images: replies.keep(body.attachments), turn: chat.events.length } })
          status(chat, 'running')
          mockTasks.said(chat.id, body.text)
          // "/compact" summarizes the chat; "demo context 91" fills it to 91%.
          const fill = /^demo context (\d+)/i.exec(body.text ?? '')
          if (fill || /^\/compact\b/.test(body.text ?? '')) {
            const timer = setTimeout(() => {
              timers.delete(timer)
              if (!sessions.includes(chat)) return
              addEvent(chat, fill
                ? { type: 'context.used', used: Number(fill[1]) * 10_000, window: 1_000_000 }
                : { type: 'note.added', text: 'This session was compacted before this message.' })
              status(chat, 'idle')
            }, 900)
            timers.add(timer)
            return reply(res, chat)
          }
          const long = replies.script(body.text, chat.events.length)
          if (long) {
            const next = (index) => {
              const timer = setTimeout(() => {
                timers.delete(timer)
                if (!sessions.includes(chat) || chat.status !== 'running') return
                if (index >= long.length) return status(chat, 'idle')
                addEvent(chat, long[index])
                next(index + 1)
              }, 250)
              timers.add(timer)
            }
            next(0)
            chat.updated_at = Date.now()
            return reply(res, chat)
          }
          // "demo work" plays a turn with steps, thinking and a sentence
          // between them, so the live work line can be watched.
          if (/^demo work\b/i.test(body.text ?? '')) {
            const turn = chat.events.length
            const say = (text) => ({ type: 'message.added', message: { id: randomUUID(), role: 'assistant', text, turn } })
            const run = (name, input) => ({ type: 'tool.started', name, turn, input })
            const done = (name, output, isError = false) => ({ type: 'tool.result', name, turn, output, is_error: isError })
            const script = [
              run('Bash', { command: 'git status --short', description: 'Check the working tree' }),
              done('Bash', ' M src/ChatView.jsx'),
              run('Read', { file_path: '/preview/rma/src/ChatView.jsx' }),
              done('Read', 'export default function ChatView() {}'),
              { type: 'reasoning.delta', turn, text: 'The rail folds the replies. ' },
              run('Grep', { pattern: 'workLabel' }),
              done('Grep', 'src/quiet-rail.js:122'),
              say('The rail folds the agent\'s own replies away. I\'m checking which tests pin that next.'),
              run('Bash', { command: 'npm test -- quiet-rail', description: 'Run the rail tests' }),
              done('Bash', 'pass 19'),
              run('Edit', { file_path: '/preview/rma/src/quiet-rail.js', old_string: 'fold(items)', new_string: 'group(items)' }),
              done('Edit', 'Updated successfully'),
              run('Bash', { command: 'npm run build', description: 'Build the console' }),
              done('Bash', 'error: missing export', true),
              say('Done. The replies stay in the thread now; the build error is a missing export I will fix next.'),
            ]
            const next = (index) => {
              const timer = setTimeout(() => {
                timers.delete(timer)
                if (!sessions.includes(chat) || chat.status !== 'running') return
                if (index >= script.length) return status(chat, 'idle')
                addEvent(chat, script[index])
                next(index + 1)
              }, script[index]?.type === 'tool.result' ? 1600 : 500)
              timers.add(timer)
            }
            next(0)
            chat.updated_at = Date.now()
            return reply(res, chat)
          }
          const timer = setTimeout(() => {
            timers.delete(timer)
            if (!sessions.includes(chat) || chat.status !== 'running') return
            const used = models.replied(chat)
            const from = used ? `Sample reply from ${used.model} through ${used.source}. ` : ''
            addEvent(chat, { type: 'message.added', message: { id: randomUUID(), role: 'assistant', text: from + 'Sample response: your message reached the mock backend. This preview uses the real chat components, menus and styles. Changes to the app update here automatically.', turn: chat.events.length } })
            status(chat, 'idle')
          }, 600)
          timers.add(timer)
        } else return reply(res, { error: `Mock action not implemented: ${action}` }, 501)
        chat.updated_at = Date.now()
        return reply(res, chat)
      }
      return reply(res, { error: `Mock route not implemented: ${method} ${path}` }, 501)
    } catch (error) {
      if (!res.headersSent) reply(res, error instanceof Refusal ? error.body : { error: error.message }, error instanceof Refusal ? error.status : 400)
      else res.end()
    }
  }
  if (!SCENARIOS.includes(first)) throw new Error(`Unknown preview scenario: ${first}`)
  reset(first)
  return { handle, close: () => reset('empty') }
}

import assert from 'node:assert/strict'
import test from 'node:test'
import {
  AGUI_FRAMEWORK_PRESETS,
  BOTS_STORAGE_KEY,
  CONNECTOR_KINDS,
  CONNECTOR_SPECS,
  refsOnlyUsedBy,
  GUARD_PRECEDENCE,
  MAX_HANDOFF_HOPS,
  MEMORY_MODES,
  STARTER_TEMPLATES,
  addOwnerIdentity,
  checkBotAccess,
  checkHandoffHop,
  cleanConnector,
  countNeedsYou,
  createBotFromTemplate,
  createBotsClient,
  createConnectorAcl,
  emptyAcl,
  emptyBotsWorkspace,
  filterTemplates,
  groupBotsForSidebar,
  isSecretDirname,
  isSecretFilename,
  listMemorySnapshots,
  loadLocalBotsState,
  looksLikeRawSecret,
  normalizeBotBundle,
  normalizeHandle,
  normalizeQuestion,
  partitionBotThreads,
  previewBotImport,
  promoteSuggestionToAutomation,
  recordMemoryWrite,
  replyToBotThread,
  requiresExternalExposureWarning,
  restoreMemorySnapshot,
  saveLocalBotsState,
  slugifyBotId,
  toggleBotAutomation,
  undoMemory,
  uniqueBotId,
  upsertConnectorAcl,
  validateBackend,
  validateBotId,
  validateConnector,
  validateConnectorsConfig,
  validateKeychainRef,
} from './bots.js'

function memoryStorage() {
  const map = new Map()
  return {
    getItem: (key) => (map.has(key) ? map.get(key) : null),
    setItem: (key, value) => map.set(key, String(value)),
    removeItem: (key) => map.delete(key),
  }
}

test('matches the 12 openremote-bots starter templates, 7 connector kinds, memory modes, and Guard order', () => {
  assert.equal(STARTER_TEMPLATES.length, 12)
  assert.deepEqual(
    STARTER_TEMPLATES.map((t) => t.id),
    [
      'pr-reviewer',
      'ci-flake-investigator',
      'morning-repo-digest',
      'issue-triager',
      'dependency-bumper',
      'docs-syncer',
      'security-scanner',
      'release-notes-drafter',
      'test-coverage-scout',
      'flaky-test-quarantine',
      'accessibility-reviewer',
      'stale-pr-nudger',
    ],
  )
  assert.deepEqual(CONNECTOR_KINDS, ['telegram', 'slack', 'discord', 'github', 'linear', 'google', 'webhook'])
  assert.deepEqual(MEMORY_MODES.map((m) => m.id), ['openremote', 'harness_native'])
  assert.deepEqual(
    GUARD_PRECEDENCE.map((g) => g.id),
    ['explicit_deny', 'hardcoded_high_risk_guard', 'lasting_only_prompt', 'explicit_allow', 'default_ask'],
  )
  assert.equal(requiresExternalExposureWarning('full_access'), true)
  assert.equal(requiresExternalExposureWarning('ask_for_approval'), false)
  assert.equal(filterTemplates(STARTER_TEMPLATES, { category: 'reliability' }).length, 2)
  assert.equal(filterTemplates(STARTER_TEMPLATES, { query: 'wcag' }).length, 0)
  assert.equal(filterTemplates(STARTER_TEMPLATES, { query: 'keyboard' })[0].id, 'accessibility-reviewer')
})

test('validates bot ids, Windows reserved names, handles, slugs, and 3-hop handoff cap', () => {
  assert.equal(validateBotId('pr-reviewer'), null)
  assert.ok(validateBotId('../escape'))
  assert.ok(validateBotId('CON'.toLowerCase()))
  assert.ok(validateBotId('nul'))
  assert.ok(validateBotId('-leading-dash'))
  assert.deepEqual(normalizeHandle('  @PR-Reviewer  '), { ok: true, value: 'pr-reviewer' })
  assert.equal(normalizeHandle('bad handle!').ok, false)
  assert.equal(slugifyBotId('My Cool Bot!!'), 'my-cool-bot')
  assert.equal(slugifyBotId('con'), 'imported-bot')
  assert.equal(uniqueBotId('pr-reviewer', ['pr-reviewer', 'pr-reviewer-2']), 'pr-reviewer-3')

  assert.equal(MAX_HANDOFF_HOPS, 3)
  assert.deepEqual(checkHandoffHop(0), { ok: true, hops: 1 })
  assert.deepEqual(checkHandoffHop(2), { ok: true, hops: 3 })
  assert.equal(checkHandoffHop(3).ok, false)
})

test('rejects pasted raw secrets and unknown fields on connectors while accepting keychain refs', () => {
  assert.equal(validateKeychainRef('slack.bot_token_ref', 'openremote/bots/slack-bot:v1'), null)
  assert.equal(validateKeychainRef('slack.bot_token_ref', 'asia/slack-bot'), null)
  assert.equal(looksLikeRawSecret('xoxb-123456-abcdef'), true)
  assert.equal(looksLikeRawSecret('ghp_1234567890abcdef123456'), true)
  assert.equal(looksLikeRawSecret('123456789:AAHfdskjfhskjdfhskjdfhskjdfh'), true)
  assert.equal(looksLikeRawSecret('AKIAIOSFODNN7EXAMPLE'), true)
  assert.equal(looksLikeRawSecret('eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.signaturevalue123456'), true)

  assert.ok(validateConnector({ kind: 'slack', enabled: true, bot_token_ref: 'xoxb-secret', app_token_ref: 'openremote/app' }))
  assert.ok(validateConnector({ kind: 'telegram', enabled: true, bot_token_ref: 'openremote/tg', token: 'raw' }))
  assert.equal(
    validateConnectorsConfig({
      version: 1,
      connectors: [
        cleanConnector({ kind: 'webhook', id: 'ci-hook', signing_secret_ref: 'openremote/hook-1' }),
        cleanConnector({ kind: 'webhook', id: 'ci-hook', signing_secret_ref: 'openremote/hook-2' }),
      ],
    })?.includes('Duplicate webhook id'),
    true,
  )
})

test('checkBotAccess fails closed, respects explicit deny over owner, and supports event wildcards', () => {
  let acl = emptyAcl('Alex')
  acl = addOwnerIdentity(acl, 'github', '@alex')
  // No rule yet: owner allowed, stranger denied with owner hint.
  assert.equal(checkBotAccess(acl, { connector: 'github', requester_id: 'alex' }).decision, 'allowed')
  const stranger = checkBotAccess(acl, { connector: 'github', requester_id: 'mallory' })
  assert.equal(stranger.decision, 'denied')
  assert.equal(stranger.reason, 'no_connector_rule')
  assert.equal(stranger.owner_hint, 'Ask Alex to authorize you in RMA')

  // Rule with channel & wildcard event filter + explicit deny beating owner.
  const rule = {
    ...createConnectorAcl('github'),
    allowed_requesters: ['teammate'],
    denied_requesters: ['alex'],
    allowed_channels: ['org/repo'],
    allowed_events: ['pull_request.*'],
  }
  acl = upsertConnectorAcl(acl, rule)
  assert.equal(
    checkBotAccess(acl, { connector: 'github', requester_id: 'alex', channel_id: 'org/repo', event: 'pull_request.opened' }).reason,
    'explicitly_denied',
  )
  assert.equal(
    checkBotAccess(acl, { connector: 'github', requester_id: 'teammate', channel_id: 'org/repo', event: 'pull_request.opened' }).decision,
    'allowed',
  )
  assert.equal(
    checkBotAccess(acl, { connector: 'github', requester_id: 'teammate', channel_id: 'org/repo', event: 'issues.opened' }).reason,
    'event_not_allowed',
  )
  assert.equal(
    checkBotAccess(acl, { connector: 'github', requester_id: 'teammate', channel_id: 'other/repo', event: 'pull_request.opened' }).reason,
    'channel_not_allowed',
  )
})

test('blank and template-based bot creation leave both schedules to the bot', () => {
  for (const template of [null, 'pr-reviewer']) {
    const { config, automations } = createBotFromTemplate(template)
    assert.equal(config.look_around_cron, '@auto')
    assert.equal(config.memory_upkeep_cron, '@auto')
    assert.deepEqual(automations, [])
  }
})

test('memory snapshot history records pre-write snapshots and supports reversible 1-click Undo', () => {
  let bot = createBotFromTemplate('pr-reviewer', { now: 1_700_000_000_000 })
  const original = bot.memory_md
  bot = recordMemoryWrite(bot, '# Memory\n\n- v2 note\n', { now: 1_700_000_001_000 })
  bot = recordMemoryWrite(bot, '# Memory\n\n- v3 note\n', { now: 1_700_000_002_000 })
  const snaps = listMemorySnapshots(bot.memory_history)
  assert.equal(snaps.length, 2)
  assert.match(snaps[0].id, /^\d{8}T\d{6}Z-2\.md$/)
  assert.equal(snaps[0].content, '# Memory\n\n- v2 note\n')

  const undone = undoMemory(bot, { now: 1_700_000_003_000 })
  assert.ok(undone)
  assert.equal(undone.bundle.memory_md, '# Memory\n\n- v2 note\n')
  assert.equal(undone.bundle.memory_history.length, 3)

  const oldest = restoreMemorySnapshot(undone.bundle, snaps[1].id, { now: 1_700_000_004_000 })
  assert.equal(oldest.bundle.memory_md, original)
})

test('previewBotImport strips secrets, refuses symlinks, downgrades permissions, and pauses all automations', () => {
  assert.equal(isSecretFilename('.env.local'), true)
  assert.equal(isSecretFilename('service.pem'), true)
  assert.equal(isSecretFilename('bot.token.json'), true)
  assert.equal(isSecretFilename('SOUL.md'), false)
  assert.equal(isSecretDirname('.ssh'), true)
  assert.equal(isSecretDirname('credentials'), true)

  const result = previewBotImport([
    { relativePath: 'my-bot/SOUL.md', content: '# Reviewer\nCheck code.\n' },
    { relativePath: 'my-bot/MEMORY.md', content: '# Notes\nKeep tests fast.\n' },
    { relativePath: 'my-bot/.env', content: 'API_KEY=secret' },
    { relativePath: 'my-bot/.ssh/id_ed25519', content: 'private' },
    { relativePath: 'my-bot/link.md', content: 'x', isSymlink: true },
    { relativePath: 'my-bot/connectors.json', content: JSON.stringify({ slack: { bot_token: 'xoxb-1234567890' } }) },
    {
      relativePath: 'my-bot/pandacode-bot.json',
      content: JSON.stringify({
        name: 'Release Scout',
        permission_mode: 'full_access',
        memory_mode: 'harness_native',
        api_key: 'sk-should-be-stripped',
        automations: [{ name: 'Nightly scan', schedule: '0 2 * * *', prompt: 'scan', paused: false }],
      }),
    },
  ])

  assert.equal(result.ok, true)
  assert.equal(result.detected_layout, 'panda_code')
  assert.equal(result.permission_downgraded, true)
  assert.equal(result.bundle.config.permission_mode, 'ask_for_approval')
  assert.equal(result.bundle.config.memory_mode, 'harness_native')
  assert.equal(result.bundle.config.paused, true)
  assert.equal(result.automations.length, 1)
  assert.equal(result.automations[0].paused, true)
  assert.equal(result.bundle.connectors.connectors.length, 0)
  assert.ok(result.skipped.some((s) => s.relative_path === '.env' && s.reason === 'secret_file'))
  assert.ok(result.skipped.some((s) => s.relative_path === '.ssh' && s.reason === 'secret_directory'))
  assert.ok(result.skipped.some((s) => s.relative_path === 'link.md' && s.reason === 'symlink_refused'))
  assert.ok(result.skipped.some((s) => s.relative_path === 'connectors.json' && s.reason === 'secret_file'))
  assert.ok(result.skipped.some((s) => s.relative_path === 'pandacode-bot.json#api_key' && s.reason === 'secret_metadata_field'))
})

test('sidebar grouping, thread actions, suggestion promotion, and local fallback client work safely', async () => {
  const storage = memoryStorage()
  storage.setItem(BOTS_STORAGE_KEY, '{corrupt')
  assert.deepEqual(loadLocalBotsState(storage), emptyBotsWorkspace())

  let a = createBotFromTemplate('pr-reviewer', { now: 100 })
  a.automations = [{ id: 'test-automation', paused: true }]
  a.threads = [
    { id: 'th-1', title: 'Approve PR #42 comment', status: 'needs_you', updated_at: 10, quick_replies: ['Approve', 'Revise'] },
    { id: 'th-2', title: 'Checking CI logs', status: 'in_progress', updated_at: 20 },
  ]
  const b = createBotFromTemplate('docs-syncer', { now: 200 })
  const c = createBotFromTemplate('stale-pr-nudger', { now: 300 })

  const grouped = groupBotsForSidebar([a, b, c], ['docs-syncer'], '')
  assert.equal(grouped.totalNeedsYou, 1)
  assert.deepEqual(grouped.needsYou.map((x) => x.config.id), ['pr-reviewer'])
  assert.deepEqual(grouped.pinned.map((x) => x.config.id), ['docs-syncer'])
  assert.deepEqual(grouped.bots.map((x) => x.config.id), ['stale-pr-nudger'])

  const replied = replyToBotThread(a, 'th-1', 'Approve', { now: 50 })
  const parts = partitionBotThreads(replied.threads)
  assert.equal(parts.needsYou.length, 0)
  assert.equal(parts.active.length, 2)

  const toggled = toggleBotAutomation(replied, replied.automations[0].id)
  assert.equal(toggled.automations[0].paused, false)

  const promoted = promoteSuggestionToAutomation(
    { ...b, suggestions: [{ id: 'sug-1', title: 'Weekly docs check', schedule_or_event: '0 9 * * 1', prompt: 'diff docs' }] },
    'sug-1',
  )
  assert.equal(promoted.suggestions.length, 0)
  assert.equal(promoted.automations.at(-1).paused, true)

  // Client adapter falls back cleanly when daemon returns 404 on /bots.
  const fakeApi = {
    ready: true,
    call: async () => {
      const err = new Error('404 not found')
      err.status = 404
      throw err
    },
  }
  const client = createBotsClient({ api: fakeApi, storage })
  const initial = await client.list()
  assert.equal(initial.source, 'local-fallback')
  const saved = await client.saveBot(a, initial.workspace)
  assert.equal(saved.source, 'local-fallback')
  assert.equal(saved.saved, true)
  assert.equal(saveLocalBotsState(saved.workspace, storage), true)
  assert.equal(loadLocalBotsState(storage).bots.length, 1)
  const afterDelete = await client.deleteBot('pr-reviewer', saved.workspace)
  assert.equal(afterDelete.workspace.bots.length, 0)
})

test('createBotsClient aligns with daemon /bots?include=full, hydrates bare summaries, and sends flat create/update payloads', async () => {
  const storage = memoryStorage()
  const calls = []
  const fakeApi = {
    ready: true,
    call: async (method, path, body) => {
      calls.push({ method, path, body })
      if (method === 'GET' && path === '/bots?include=full') {
        return {
          bots: [
            {
              id: 'docs-bot',
              name: 'Docs Bot',
              handle: 'docs-bot',
              harness_id: 'claude',
              permission_mode: 'ask_for_approval',
              memory_mode: 'openremote',
              enabled: true,
              paused: false,
            },
          ],
        }
      }
      if (method === 'GET' && path === '/bots/docs-bot') {
        return {
          bot: {
            id: 'docs-bot',
            name: 'Docs Bot',
            handle: 'docs-bot',
            harness_id: 'claude',
            permission_mode: 'ask_for_approval',
            memory_mode: 'openremote',
            enabled: true,
            paused: false,
          },
          soul_md: '# Docs Bot\nKeep docs accurate.\n',
          memory_md: '# Memory\n- Checked.\n',
          connectors: { version: 1, connectors: [] },
          acl: { version: 1, owner: 'Alex', owner_identities: [], rules: [] },
          automations: [],
        }
      }
      if (method === 'POST' && path === '/bots') {
        return {
          bot: {
            id: body.id,
            name: body.name,
            handle: body.handle,
            harness_id: body.harness_id,
            permission_mode: body.permission_mode,
            memory_mode: body.memory_mode,
            look_around_cron: body.look_around_cron,
            memory_upkeep_cron: body.memory_upkeep_cron,
            enabled: true,
            paused: false,
          },
          soul_md: body.soul_md,
          memory_md: body.memory_md,
        }
      }
      if (method === 'PUT' && path.startsWith('/bots/')) {
        return { bot: { id: 'pr-reviewer', ...body } }
      }
      return {}
    },
  }

  const client = createBotsClient({ api: fakeApi, storage })
  const listed = await client.list()
  assert.equal(listed.source, 'daemon')
  assert.equal(listed.workspace.bots.length, 1)
  assert.equal(listed.workspace.bots[0].config.id, 'docs-bot')
  assert.equal(listed.workspace.bots[0].soul_md, '# Docs Bot\nKeep docs accurate.\n')
  assert.equal(listed.workspace.bots[0].acl.owner, 'Alex')

  const fresh = createBotFromTemplate('pr-reviewer', { now: 1000 })
  const created = await client.saveBot(fresh, listed.workspace)
  assert.equal(created.source, 'daemon')
  const postCall = calls.find((c) => c.method === 'POST' && c.path === '/bots')
  assert.ok(postCall)
  assert.equal(postCall.body.id, 'pr-reviewer')
  assert.equal(postCall.body.harness_id, 'claude')
  assert.equal(created.workspace.bots.find((b) => b.config.id === 'pr-reviewer').config.look_around_cron, '@auto')
  assert.equal(postCall.body.memory_upkeep_cron, '@auto')
  assert.equal(typeof postCall.body.soul_md, 'string')

  const edited = {
    ...fresh,
    config: { ...fresh.config, look_around_cron: null, memory_upkeep_cron: '0 8 * * 1-5' },
    soul_md: '# Updated Soul\n',
  }
  await client.saveBot(edited, created.workspace)
  const putCall = calls.find((c) => c.method === 'PUT' && c.path === '/bots/pr-reviewer')
  assert.equal(putCall.body.look_around_cron, null, 'Off is distinct from Auto')
  assert.equal(putCall.body.memory_upkeep_cron, '0 8 * * 1-5')
  assert.ok(calls.some((c) => c.method === 'PUT' && c.path === '/bots/pr-reviewer/soul'))
  assert.equal(calls.some((c) => c.method === 'PUT' && c.path === '/bots/pr-reviewer/memory'), false)
})

test('AGUI_FRAMEWORK_PRESETS and normalizeBotBundle preserve v2 backend, delegation, preferences, guard_rules, and questions', () => {
  assert.deepEqual(
    AGUI_FRAMEWORK_PRESETS.map((p) => p.id),
    [
      'langgraph',
      'langgraph-ts',
      'mastra',
      'crewai',
      'pydantic-ai',
      'claude-agent-sdk',
      'openai-agents-sdk',
      'llamaindex',
      'agno',
      'google-adk',
      'antigravity',
      'microsoft-agent-framework',
      'strands',
      'strands-harness',
      'ag2',
      'langroid',
      'byo-url',
    ],
  )

  const normalized = normalizeBotBundle({
    config: {
      id: 'ops-bot',
      name: 'Ops Watch',
      title: 'Site Reliability Lead',
      handle: 'ops',
      harness_id: 'claude',
      backend: {
        kind: 'remote_ag_ui',
        endpoint: 'https://agent.example.com/agui',
        framework: 'langgraph',
        auth_header_secret_ref: 'openremote/bots/ops-agui',
      },
      visibility: 'public',
      isolated_computer: true,
      delegation_bot_ids: ['sec-bot', 'ops-bot', '../bad', 'sec-bot'],
      skill_slugs: ['incident-triage', 'incident-triage'],
      deleted_at: null,
    },
    preferences: {
      pinned: true,
      hidden: false,
      paused_for_user: true,
      notify_level: 'needs_you_only',
    },
    guard_rules: [
      { id: 'deny-prod', kind: 'deny', tool: 'bash', pattern: 'prod-db', match_mode: 'contains' },
    ],
    questions: [
      {
        id: 'q-1',
        bot_id: 'ops-bot',
        question: 'Restart staging cluster?',
        suggested_replies: ['Yes', 'Wait'],
        created_at: 1_700_000_000_000,
      },
    ],
  })

  assert.ok(normalized)
  assert.equal(normalized.config.title, 'Site Reliability Lead')
  assert.equal(normalized.config.backend.kind, 'remote_ag_ui')
  assert.equal(normalized.config.backend.framework, 'langgraph')
  assert.equal(normalized.config.visibility, 'public')
  assert.equal(normalized.config.isolated_computer, true)
  // Self-delegation, invalid ids, and duplicates are stripped.
  assert.deepEqual(normalized.config.delegation_bot_ids, ['sec-bot'])
  assert.deepEqual(normalized.config.skill_slugs, ['incident-triage'])
  assert.equal(normalized.preferences.pinned, true)
  assert.equal(normalized.preferences.notify_level, 'needs_you_only')
  assert.equal(normalized.guard_rules.length, 1)
  assert.equal(normalized.guard_rules[0].id, 'deny-prod')
  assert.equal(normalized.questions.length, 1)
  assert.equal(countNeedsYou(normalized), 1)

  // Mastra backend validation rejects raw secret in auth_header_secret_ref.
  assert.equal(
    validateBackend({
      kind: 'remote_mastra',
      base_url: 'https://mastra.example.com',
      agent_id: 'researcher',
      auth_header_secret_ref: 'openremote/bots/mastra-auth',
    }),
    null,
  )
  assert.ok(
    validateBackend({
      kind: 'remote_ag_ui',
      endpoint: 'https://agent.example.com/agui',
      auth_header_secret_ref: 'Bearer sk-live-secret',
    }),
  )

  // Hidden bots are counted and excluded until showHidden is true.
  const hiddenBot = normalizeBotBundle({
    config: { id: 'quiet-bot', name: 'Quiet Bot', handle: 'quiet', harness_id: 'claude' },
    preferences: { hidden: true },
  })
  const collapsed = groupBotsForSidebar([normalized, hiddenBot], [], '')
  assert.equal(collapsed.hiddenCount, 1)
  assert.equal(collapsed.bots.length, 0)
  assert.equal(collapsed.needsYou.length, 1)
  const expanded = groupBotsForSidebar([normalized, hiddenBot], [], '', { showHidden: true })
  assert.equal(expanded.bots.length, 1)
  assert.equal(expanded.bots[0].config.id, 'quiet-bot')
})

test('createBotsClient wires daemon undo, automations, guard, groups, secrets, duplicate, preferences, questions, test-connection, boundaries, what-if, audit CSV, and chief-of-staff', async () => {
  const storage = memoryStorage()
  const calls = []
  const fakeApi = {
    ready: true,
    call: async (method, path, body, opts) => {
      calls.push({ method, path, body, opts })
      if (method === 'GET' && path === '/bots?include=full') {
        return {
          bots: [
            {
              config: {
                id: 'ops-bot',
                name: 'Ops Bot',
                handle: 'ops-bot',
                harness_id: 'claude',
                permission_mode: 'ask_for_approval',
                memory_mode: 'openremote',
                enabled: true,
                paused: false,
              },
              soul_md: '# Ops\n',
              memory_md: 'v2 memory',
              memory_history: [{ id: '20260101T000000Z-1.md', timestamp: '20260101T000000Z', seq: 1, size_bytes: 9 }],
              preferences: { pinned: true, hidden: false, paused_for_user: false, notify_level: 'all' },
              guard_rules: [{ id: 'deny-rm', kind: 'deny', pattern: 'rm -rf', match_mode: 'contains' }],
              questions: [
                {
                  id: 'q-42',
                  bot_id: 'ops-bot',
                  question: 'Approve canary rollback?',
                  suggested_replies: ['Approve', 'Hold'],
                  created_at: 1000,
                },
              ],
              automations: [
                { id: 'auto-1', name: 'Hourly check', trigger_type: 'cron', schedule_or_event: '0 * * * *', prompt: 'check', paused: true },
              ],
            },
          ],
          groups: [
            { id: 'release-crew', name: 'Release Crew', bot_ids: ['ops-bot'], note: 'Handoffs', created_at: 500 },
          ],
        }
      }
      if (method === 'POST' && path === '/bots/ops-bot/memory/undo') {
        return {
          bot_id: 'ops-bot',
          restored_snapshot: { id: '20260101T000000Z-1.md', timestamp: '20260101T000000Z', seq: 1, size_bytes: 9 },
          content: 'v1 memory',
          previous_content: 'v2 memory',
        }
      }
      if (method === 'POST' && path === '/bots/ops-bot/duplicate') {
        return {
          bot: {
            id: body.id,
            name: body.name,
            handle: body.handle,
            harness_id: 'claude',
            enabled: true,
            paused: false,
          },
          soul_md: '# Ops\n',
          memory_md: '',
        }
      }
      if (method === 'POST' && path === '/bots/ops-bot/preferences') {
        return { preferences: { pinned: false, hidden: true, paused_for_user: false, notify_level: 'all' } }
      }
      if (method === 'POST' && path === '/bots/ops-bot/reset') {
        return { snapshot: { id: '20260101T000100Z-2.md', timestamp: '20260101T000100Z', seq: 2, size_bytes: 9 } }
      }
      if (method === 'PUT' && path === '/bots/ops-bot/delegation') {
        return { delegation_bot_ids: body.delegation_bot_ids }
      }
      if (method === 'POST' && path === '/bots/test-connection') {
        return { ok: true, status: 200, latency_ms: 42, message: 'AG-UI endpoint reachable' }
      }
      if (method === 'POST' && path === '/bots/ops-bot/questions/q-42/respond') {
        return { ok: true, id: 'q-42' }
      }
      if (method === 'POST' && path === '/bots/ops-bot/questions/q-42/dismiss') {
        return { ok: true, id: 'q-42' }
      }
      if (method === 'POST' && path === '/approvals/apr-1/decide') {
        return { approval: { id: 'apr-1', status: 'allowed' } }
      }
      if (method === 'POST' && path === '/bots/groups') {
        return { group: body }
      }
      if (method === 'DELETE' && path.startsWith('/bots/groups/')) {
        return { deleted: true }
      }
      if (method === 'GET' && path === '/bots/secrets') {
        return { refs: ['openremote/bots/ops/slack'] }
      }
      if (method === 'POST' && path === '/bots/secrets') {
        return { saved: true }
      }
      if (method === 'POST' && path === '/bots/secrets/delete') {
        return { deleted: true }
      }
      if (method === 'GET' && path === '/boundaries') {
        return { boundaries: [{ id: 'bnd-1', name: 'No shell in routines', effect: 'forbid', action: 'run_command' }] }
      }
      if (method === 'PUT' && path === '/boundaries') {
        return { boundaries: body.rules }
      }
      if (method === 'POST' && path === '/boundaries/translate') {
        return { rule: { id: 'bnd-2', name: body.text, effect: 'forbid', action: 'run_command', cedar_text: 'forbid(...);' } }
      }
      if (method === 'POST' && path === '/what-if/check') {
        return { final_verdict: { verdict: 'ask', reason: 'High-risk guard' }, layers: [{ layer: 'safety_guard', outcome: 'always_ask', detail: 'force push' }] }
      }
      if (method === 'GET' && path.startsWith('/audit-events/export')) {
        return 'id,outcome,bot_id\nev-1,allowed,ops-bot\n'
      }
      if (method === 'GET' && path === '/chief-of-staff') {
        return { chief_of_staff: { enabled: false, bot_id: 'chief-of-staff', cadence: 'every4_hours' } }
      }
      if (method === 'POST' && path === '/chief-of-staff/setup') {
        return { chief_of_staff: { enabled: true, ...body } }
      }
      if (method === 'PUT' && path === '/chief-of-staff/instructions') {
        return { chief_of_staff: { enabled: true, instructions: body.instructions } }
      }
      if (method === 'PUT' && path === '/bots/ops-bot') {
        return { bot: { id: 'ops-bot', ...body } }
      }
      if (method === 'PUT' && path === '/bots/ops-bot/guard') {
        return { rules: body.rules }
      }
      if (method === 'PUT' && path === '/bots/ops-bot/automations') {
        return { automations: body.automations }
      }
      return {}
    },
  }

  const client = createBotsClient({ api: fakeApi, storage })

  // 1. Hydrate full list with preferences, guard_rules, questions, automations, and groups.
  const listed = await client.list()
  assert.equal(listed.source, 'daemon')
  assert.deepEqual(listed.workspace.pinned, ['ops-bot'])
  assert.equal(listed.workspace.groups.length, 1)
  assert.equal(listed.workspace.bots[0].guard_rules.length, 1)
  assert.equal(listed.workspace.bots[0].questions.length, 1)
  assert.equal(listed.workspace.bots[0].automations.length, 1)

  // 2. saveBot persists changed automations and guard_rules via dedicated daemon routes.
  const updatedBot = {
    ...listed.workspace.bots[0],
    automations: [{ ...listed.workspace.bots[0].automations[0], paused: false }],
    guard_rules: [
      ...listed.workspace.bots[0].guard_rules,
      { id: 'allow-status', kind: 'allow', tool: 'bash', pattern: 'git status', match_mode: 'exact' },
    ],
  }
  const afterSave = await client.saveBot(updatedBot, listed.workspace)
  assert.ok(calls.some((c) => c.method === 'PUT' && c.path === '/bots/ops-bot/automations'))
  assert.ok(calls.some((c) => c.method === 'PUT' && c.path === '/bots/ops-bot/guard'))

  // 3. Real daemon undoMemory hits POST /bots/ops-bot/memory/undo.
  const undone = await client.undoMemory('ops-bot', afterSave.workspace)
  assert.equal(undone.source, 'daemon')
  assert.equal(undone.content, 'v1 memory')
  assert.equal(undone.workspace.bots[0].memory_md, 'v1 memory')
  assert.ok(calls.some((c) => c.method === 'POST' && c.path === '/bots/ops-bot/memory/undo'))

  // 4. Duplicate, preferences, reset, delegation, test-connection.
  const duped = await client.duplicateBot('ops-bot', { name: 'Ops Clone' }, undone.workspace)
  assert.equal(duped.source, 'daemon')
  assert.ok(calls.some((c) => c.method === 'POST' && c.path === '/bots/ops-bot/duplicate'))
  assert.equal(duped.workspace.bots.length, 2)

  const prefRes = await client.updatePreferences('ops-bot', { pinned: false, hidden: true }, duped.workspace)
  assert.ok(calls.some((c) => c.method === 'POST' && c.path === '/bots/ops-bot/preferences'))
  assert.deepEqual(prefRes.workspace.pinned, [])
  assert.equal(prefRes.workspace.bots.find((b) => b.config.id === 'ops-bot').preferences.hidden, true)

  const resetRes = await client.resetMemory('ops-bot', prefRes.workspace)
  assert.ok(calls.some((c) => c.method === 'POST' && c.path === '/bots/ops-bot/reset'))
  assert.equal(resetRes.workspace.bots.find((b) => b.config.id === 'ops-bot').memory_md, '')

  const delRes = await client.saveDelegation('ops-bot', ['ops-bot', 'ops-bot-copy'], resetRes.workspace)
  const delCall = calls.find((c) => c.method === 'PUT' && c.path === '/bots/ops-bot/delegation')
  assert.ok(delCall)
  assert.deepEqual(delCall.body.delegation_bot_ids, ['ops-bot-copy'])
  assert.deepEqual(delRes.delegation_bot_ids, ['ops-bot-copy'])

  const connRes = await client.testConnection({
    endpoint: 'https://agent.example.com/agui',
    framework: 'langgraph',
    auth_header_secret_ref: 'openremote/bots/ops-agui',
  })
  assert.equal(connRes.ok, true)
  assert.equal(connRes.latency_ms, 42)
  assert.ok(calls.some((c) => c.method === 'POST' && c.path === '/bots/test-connection'))

  // 5. Real Needs You question respond/dismiss & approval decision.
  const qResp = await client.respondQuestion('ops-bot', 'q-42', 'Approve', delRes.workspace)
  assert.ok(calls.some((c) => c.method === 'POST' && c.path === '/bots/ops-bot/questions/q-42/respond'))
  assert.equal(qResp.workspace.bots.find((b) => b.config.id === 'ops-bot').questions[0].status, 'answered')
  await client.dismissQuestion('ops-bot', 'q-42', delRes.workspace)
  assert.ok(calls.some((c) => c.method === 'POST' && c.path === '/bots/ops-bot/questions/q-42/dismiss'))
  const aprRes = await client.decideApproval('apr-1', 'allow_once')
  assert.equal(aprRes.approval.status, 'allowed')
  assert.ok(calls.some((c) => c.method === 'POST' && c.path === '/approvals/apr-1/decide'))

  // 6. Daemon-persisted Bot Groups.
  const grpSaved = await client.saveGroup({ id: 'triage-team', name: 'Triage Team', bot_ids: ['ops-bot'] }, qResp.workspace)
  assert.ok(calls.some((c) => c.method === 'POST' && c.path === '/bots/groups'))
  assert.equal(grpSaved.workspace.groups.length, 2)
  const grpDeleted = await client.deleteGroup('triage-team', grpSaved.workspace)
  assert.ok(calls.some((c) => c.method === 'DELETE' && c.path === '/bots/groups/triage-team'))
  assert.equal(grpDeleted.workspace.groups.length, 1)

  // 7. Write-only Vault secrets (never written to localStorage).
  const secretList = await client.listSecretRefs()
  assert.deepEqual(secretList.refs, ['openremote/bots/ops/slack'])
  await client.setSecret('openremote/bots/ops/github', 'ghp_supersecretvalue123456')
  assert.ok(calls.some((c) => c.method === 'POST' && c.path === '/bots/secrets'))
  assert.equal(storage.getItem(BOTS_STORAGE_KEY), null)
  await client.deleteSecret('openremote/bots/ops/github')
  assert.ok(calls.some((c) => c.method === 'POST' && c.path === '/bots/secrets/delete'))

  // 8. Boundaries, What-If, Audit CSV, and Chief of Staff.
  const bList = await client.listBoundaries()
  assert.equal(bList.boundaries.length, 1)
  const translated = await client.translateBoundary('Never run shell commands during routines')
  assert.equal(translated.rule.action, 'run_command')
  await client.saveBoundaries([...bList.boundaries, translated.rule])
  assert.ok(calls.some((c) => c.method === 'PUT' && c.path === '/boundaries'))

  const whatIf = await client.checkWhatIf({ bot_id: 'ops-bot', action: 'run_command', tool_name: 'bash', command_or_target: 'git push --force' })
  assert.equal(whatIf.result.final_verdict.verdict, 'ask')
  assert.ok(calls.some((c) => c.method === 'POST' && c.path === '/what-if/check'))

  const audit = await client.exportAuditCsv({ bot_id: 'ops-bot' })
  assert.match(audit.csv, /ev-1,allowed,ops-bot/)
  const exportCall = calls.find((c) => c.method === 'GET' && c.path === '/audit-events/export?bot_id=ops-bot')
  assert.ok(exportCall)
  assert.equal(exportCall.opts?.as, 'text')

  const cos = await client.getChiefOfStaff()
  assert.equal(cos.config.bot_id, 'chief-of-staff')
  await client.setupChiefOfStaff({ cadence: 'once_daily', coverage: { 'ops-bot': 'report_to_chief' } })
  assert.ok(calls.some((c) => c.method === 'POST' && c.path === '/chief-of-staff/setup'))
  await client.updateChiefInstructions('Raise only P0 incidents.')
  assert.ok(calls.some((c) => c.method === 'PUT' && c.path === '/chief-of-staff/instructions'))

  // 9. Offline Vault setSecret refuses rather than storing plaintext in localStorage.
  const offlineClient = createBotsClient({ api: null, storage })
  await assert.rejects(() => offlineClient.setSecret('openremote/bots/offline', 'secret-token'))

  // 10. testConnection treats AgUiConnectionTestResult { reachable: false } as ok: false.
  const probeClient = createBotsClient({
    api: {
      ready: true,
      call: async () => ({ reachable: false, status_code: null, latency_ms: 5, error: 'Blocked host' }),
    },
    storage,
  })
  const blocked = await probeClient.testConnection({ endpoint: 'https://agent.example.com/agui' })
  assert.equal(blocked.ok, false)
  assert.equal(blocked.error, 'Blocked host')
})

test('a question keeps the chat that asked, and an older one has none', () => {
  const asked = { id: 'q-1', question: 'Ship?', session_id: ' chat-1 ' }
  assert.equal(normalizeQuestion(asked, 'ops-bot').session_id, 'chat-1')
  assert.equal('session_id' in normalizeQuestion({ id: 'q-2', question: 'Ship?' }, 'ops-bot'), false)
})

test('only webhooks are read, and no template promises another service', () => {
  assert.deepEqual(CONNECTOR_SPECS.filter((spec) => spec.delivers).map((spec) => spec.kind), ['webhook'])
  for (const template of STARTER_TEMPLATES) assert.deepEqual(createBotFromTemplate(template).suggestions, [], template.id)
  assert.equal(filterTemplates(STARTER_TEMPLATES, { query: 'telegram' }).length, 0)
})

test('deleting a connection takes its secrets, but not one that something else uses', () => {
  const slack = { kind: 'slack', enabled: true, bot_token_ref: 'openremote/a', app_token_ref: 'openremote/b' }
  const bots = [
    { config: { id: 'one' }, connectors: { connectors: [{ kind: 'webhook', id: 'ci', signing_secret_ref: 'openremote/hook' }, slack] } },
    { config: { id: 'two', backend: { auth_header_secret_ref: 'openremote/c' } }, connectors: { connectors: [] } },
  ]
  assert.deepEqual(refsOnlyUsedBy(bots, 'one', 1), ['openremote/a', 'openremote/b'])
  bots[1].connectors.connectors.push({ kind: 'telegram', enabled: false, bot_token_ref: 'openremote/b' })
  assert.deepEqual(refsOnlyUsedBy(bots, 'one', 1), ['openremote/a'])
  bots[1].config.backend.auth_header_secret_ref = 'openremote/a'
  assert.deepEqual(refsOnlyUsedBy(bots, 'one', 1), [])
})

import assert from 'node:assert/strict'
import test from 'node:test'
import {
  BOTS_STORAGE_KEY,
  CONNECTOR_KINDS,
  GUARD_PRECEDENCE,
  MAX_HANDOFF_HOPS,
  MEMORY_MODES,
  STARTER_TEMPLATES,
  addOwnerIdentity,
  checkBotAccess,
  checkHandoffHop,
  cleanConnector,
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
  normalizeHandle,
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

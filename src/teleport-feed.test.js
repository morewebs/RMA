import assert from 'node:assert/strict'
import test from 'node:test'
import {
  TELEPORT_STATES,
  canProceedWithTeleport,
  evaluateTeleportPreflight,
  loadTeleportPrefs,
  needsDirtyBranchConsent,
  normalizeRemoteChild,
  resolveChildMode,
  saveTeleportPrefs,
} from './teleport-ui.js'
import {
  buildShippingFeed,
  collectFeedApps,
  collectFeedProjects,
  filterFeedItems,
  groupFeedByDay,
  loadFeedFilterPrefs,
  safeExternalUrl,
  saveFeedFilterPrefs,
} from './feed.js'

const BASE_SHA = '0123456789abcdef0123456789abcdef01234567'
const OTHER_SHA = 'fedcba9876543210fedcba9876543210fedcba98'

function memoryStorage() {
  const map = new Map()
  return {
    getItem: (k) => (map.has(k) ? map.get(k) : null),
    setItem: (k, v) => map.set(k, String(v)),
  }
}

test('evaluateTeleportPreflight mirrors openremote-cloud strategies and blockers', () => {
  const inPlace = evaluateTeleportPreflight({
    chatId: 'abcdef123456',
    appId: 'claude',
    installedApps: ['claude', 'codex'],
    baseSha: BASE_SHA,
    baseCommitPresent: true,
    targetHeadSha: BASE_SHA,
    targetWorkingTreeDirty: false,
  })
  assert.equal(inPlace.ready, true)
  assert.equal(inPlace.apply_strategy.strategy, 'in_place')
  assert.equal(needsDirtyBranchConsent(inPlace), false)
  assert.equal(canProceedWithTeleport(inPlace, { enabled: true }).ok, true)

  const dirty = evaluateTeleportPreflight({
    chatId: 'abcdef123456',
    appId: 'claude',
    installedApps: ['claude'],
    baseSha: BASE_SHA,
    baseCommitPresent: true,
    targetHeadSha: BASE_SHA,
    targetWorkingTreeDirty: true,
  })
  assert.equal(dirty.ready, true)
  assert.equal(dirty.apply_strategy.strategy, 'fresh_branch')
  assert.equal(dirty.apply_strategy.isolate_worktree, true)
  assert.equal(dirty.apply_strategy.suggested_branch, 'teleport/abcdef12')
  assert.equal(needsDirtyBranchConsent(dirty), true)
  assert.equal(
    canProceedWithTeleport(dirty, { enabled: true, createBranchIfDirty: false }).ok,
    false,
  )
  assert.equal(
    canProceedWithTeleport(dirty, { enabled: true, createBranchIfDirty: true }).ok,
    true,
  )

  const differentHead = evaluateTeleportPreflight({
    chatId: 'abcdef123456',
    appId: 'codex',
    installedApps: ['codex'],
    baseSha: BASE_SHA,
    baseCommitPresent: true,
    targetHeadSha: OTHER_SHA,
    targetWorkingTreeDirty: false,
  })
  assert.equal(differentHead.ready, true)
  assert.equal(differentHead.apply_strategy.strategy, 'fresh_branch')
  assert.equal(differentHead.apply_strategy.isolate_worktree, false)

  const blocked = evaluateTeleportPreflight({
    chatId: 'abcdef123456',
    appId: 'grok',
    installedApps: ['claude'],
    baseSha: BASE_SHA,
    baseCommitPresent: false,
  })
  assert.equal(blocked.ready, false)
  assert.equal(blocked.apply_strategy, null)
  assert.equal(blocked.blockers.length, 2)
  assert.equal(canProceedWithTeleport(blocked, { enabled: true }).ok, false)

  assert.equal(
    canProceedWithTeleport(inPlace, {
      enabled: true,
      state: TELEPORT_STATES.teleportedOut,
    }).ok,
    false,
  )
})

test('resolveChildMode enforces privilege non-escalation and normalizeRemoteChild surfaces key rotation', () => {
  assert.equal(resolveChildMode('plan', 'full').ok, false)
  assert.equal(resolveChildMode('full', 'read').ok, false)
  assert.deepEqual(resolveChildMode('ask', 'full'), {
    ok: true,
    mode: 'ask',
    code: null,
    reason: null,
  })
  assert.deepEqual(resolveChildMode('full', 'ask'), {
    ok: true,
    mode: 'ask',
    code: null,
    reason: null,
  })
  assert.deepEqual(resolveChildMode('full', 'full'), {
    ok: true,
    mode: 'full',
    code: null,
    reason: null,
  })

  const rotated = normalizeRemoteChild({
    chat_id: 'c1',
    machine_name: 'mac-studio',
    harness_id: 'codex',
    status: 'running',
    access: 'ask',
    key_rotated: true,
  })
  assert.equal(rotated.machineName, 'mac-studio')
  assert.equal(rotated.keyRotated, true)
  assert.match(rotated.keyPinWarning, /Noise key changed/)

  const storage = memoryStorage()
  assert.equal(saveTeleportPrefs({ createBranchIfDirty: false }, storage), true)
  assert.equal(loadTeleportPrefs(storage).createBranchIfDirty, false)
})

test('buildShippingFeed aggregates chats, automations, and settled tasks and groups by Today/Yesterday/ISO', () => {
  const now = Date.UTC(2026, 5, 10, 15, 0, 0)
  const todayTs = Date.UTC(2026, 5, 10, 11, 30, 0)
  const yesterdayTs = Date.UTC(2026, 5, 9, 17, 15, 0)
  const earlierTs = Date.UTC(2026, 5, 6, 9, 0, 0)

  const items = buildShippingFeed({
    chats: [
      {
        id: 'chat-1',
        title: 'Add session teleport preflight',
        status: 'done',
        completedAt: todayTs,
        projectId: 'proj-a',
        projectName: 'OpenRemote',
        harness: 'claude',
        commits: [{ sha: '89d4817abcdef', message: 'Add preflight checks' }],
        prUrl: 'https://github.com/org/repo/pull/88',
        prLabel: 'PR #88',
      },
      {
        id: 'chat-active',
        title: 'Still running chat',
        status: 'running',
        completedAt: todayTs,
      },
    ],
    automations: [
      {
        id: 'auto-1',
        name: 'Nightly dependency audit',
        status: 'completed',
        completedAt: yesterdayTs,
        projectId: 'proj-b',
        projectName: 'Infra',
        harness: 'codex',
      },
      {
        id: 'auto-failed',
        name: 'Failed run excluded',
        status: 'failed',
        completedAt: yesterdayTs,
      },
    ],
    boardTasks: [
      {
        id: 'task-1',
        title: 'Ship dark tokens pass',
        stage: 'settled',
        settledAt: earlierTs,
        projectId: 'proj-a',
        projectName: 'OpenRemote',
      },
      {
        id: 'task-pending',
        title: 'Backlog item excluded',
        stage: 'pending',
        settledAt: earlierTs,
      },
    ],
  })

  assert.equal(items.length, 3)
  assert.deepEqual(
    collectFeedProjects(items).map((p) => p.id),
    ['proj-b', 'proj-a'],
  )
  assert.deepEqual(
    collectFeedApps(items).map((a) => a.id),
    ['claude', 'codex'],
  )

  const groups = groupFeedByDay(items, { now, utc: true })
  assert.deepEqual(
    groups.map((g) => g.label),
    ['Today', 'Yesterday', '2026-06-06'],
  )

  assert.equal(filterFeedItems(items, { projectId: 'proj-a' }).length, 2)
  assert.equal(filterFeedItems(items, { appId: 'codex' }).length, 1)
  assert.equal(filterFeedItems(items, { kind: 'task' }).length, 1)
  assert.equal(filterFeedItems(items, { query: 'PR #88' }).length, 1)

  const storage = memoryStorage()
  assert.equal(saveFeedFilterPrefs({ kind: 'chat', projectId: 'proj-a', appId: 'claude' }, storage), true)
  assert.deepEqual(loadFeedFilterPrefs(storage), {
    kind: 'chat',
    projectId: 'proj-a',
    appId: 'claude',
  })
})

test('safeExternalUrl rejects unsafe schemes on PR links while allowing http/https', () => {
  assert.equal(safeExternalUrl('https://github.com/org/repo/pull/1'), 'https://github.com/org/repo/pull/1')
  assert.equal(safeExternalUrl('http://localhost:3000/pr/2'), 'http://localhost:3000/pr/2')
  assert.equal(safeExternalUrl('javascript:alert(1)'), '')
  assert.equal(safeExternalUrl('data:text/html,<script>alert(1)</script>'), '')
  assert.equal(safeExternalUrl('file:///etc/passwd'), '')

  const feed = buildShippingFeed({
    chats: [
      {
        id: 'c-xss',
        title: 'Sanitize PR link',
        status: 'done',
        completedAt: Date.UTC(2026, 5, 10, 12, 0, 0),
        prUrl: 'javascript:alert(1)',
      },
    ],
  })
  assert.equal(feed.length, 1)
  assert.equal(feed[0].prUrl, '')
})

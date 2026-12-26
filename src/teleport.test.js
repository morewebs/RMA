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

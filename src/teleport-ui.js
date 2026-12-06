// Session Teleport preflight helpers and cross-machine orchestration child
// status normalization, aligned 1:1 with `openremote-cloud` teleport &
// orchestration types.

export const TELEPORT_STATES = Object.freeze({
  active: 'active',
  freezing: 'freezing',
  teleportedOut: 'teleported_out',
})

export const PEER_ACCESS = Object.freeze({
  read: 'read',
  ask: 'ask',
  full: 'full',
})

export const PARENT_MODES = Object.freeze({
  plan: 'plan',
  ask: 'ask',
  full: 'full',
})

export const TELEPORT_PREFS_STORAGE_KEY = 'openremote-teleport-prefs'

function defaultStorage() {
  try {
    return globalThis.localStorage ?? null
  } catch {
    return null
  }
}

function cleanString(value) {
  return typeof value === 'string' ? value.trim() : ''
}

export function isValidGitSha(sha) {
  const s = cleanString(sha)
  return (s.length === 40 || s.length === 64) && /^[0-9a-fA-F]+$/.test(s)
}

export function shortSha(sha) {
  const s = cleanString(sha)
  return s ? s.slice(0, 8) : ''
}

export function defaultTeleportBranch(chatId) {
  const id = cleanString(chatId) || 'session'
  return `teleport/${id.slice(0, 8)}`
}

export function teleportStateLabel(state) {
  switch (state) {
    case TELEPORT_STATES.freezing:
      return 'Freezing source chat'
    case TELEPORT_STATES.teleportedOut:
      return 'Teleported out (read-only)'
    default:
      return 'Active'
  }
}

export function acceptsTeleportInput(state) {
  return (state ?? TELEPORT_STATES.active) === TELEPORT_STATES.active
}

export function normalizeApplyStrategy(raw) {
  if (!raw) return null
  if (raw === 'in_place' || raw.strategy === 'in_place') {
    return { strategy: 'in_place' }
  }
  if (raw.strategy === 'fresh_branch') {
    return {
      strategy: 'fresh_branch',
      suggested_branch: cleanString(raw.suggested_branch) || 'teleport/session',
      isolate_worktree: Boolean(raw.isolate_worktree),
      reason:
        cleanString(raw.reason) ||
        'Target working tree differs from base commit; apply on a fresh branch.',
    }
  }
  return null
}

export function normalizeTeleportPreflight(raw) {
  if (!raw || typeof raw !== 'object') {
    return {
      ready: false,
      apply_strategy: null,
      blockers: [],
      checks: {
        appInstalled: null,
        baseCommitPresent: null,
        targetWorkingTreeDirty: null,
        headMatches: null,
      },
    }
  }
  const blockers = Array.isArray(raw.blockers)
    ? raw.blockers.map((entry) => cleanString(entry)).filter(Boolean)
    : []
  const applyStrategy = normalizeApplyStrategy(raw.apply_strategy ?? raw.applyStrategy)
  const checks = raw.checks && typeof raw.checks === 'object' ? raw.checks : {}
  return {
    ready: Boolean(raw.ready) && blockers.length === 0,
    apply_strategy: applyStrategy,
    blockers,
    checks: {
      appInstalled: typeof checks.appInstalled === 'boolean' ? checks.appInstalled : null,
      baseCommitPresent:
        typeof checks.baseCommitPresent === 'boolean' ? checks.baseCommitPresent : null,
      targetWorkingTreeDirty:
        typeof checks.targetWorkingTreeDirty === 'boolean' ? checks.targetWorkingTreeDirty : null,
      headMatches: typeof checks.headMatches === 'boolean' ? checks.headMatches : null,
    },
  }
}

/**
 * Compute target preflight readiness locally from known target environment
 * facts, matching `openremote_cloud::teleport::check_preflight` 1:1.
 */
export function evaluateTeleportPreflight({
  chatId = 'session',
  appId = '',
  installedApps = [],
  baseSha = '',
  baseCommitPresent = false,
  targetHeadSha = null,
  targetWorkingTreeDirty = false,
} = {}) {
  const blockers = []
  const cleanApp = cleanString(appId)
  const cleanBase = cleanString(baseSha)
  const appInstalled = Boolean(
    cleanApp && Array.isArray(installedApps) && installedApps.includes(cleanApp),
  )

  if (cleanBase && !isValidGitSha(cleanBase)) {
    blockers.push(`Invalid git base commit SHA: ${cleanBase}`)
  }
  if (!appInstalled) {
    blockers.push(
      cleanApp
        ? `App '${cleanApp}' is not installed on the target machine.`
        : 'Source chat App is unknown on the target machine.',
    )
  }
  if (!baseCommitPresent) {
    blockers.push(
      cleanBase
        ? `Target repository does not contain base commit ${shortSha(cleanBase)} - fetch first.`
        : 'Target repository is missing the source base commit - fetch first.',
    )
  }

  const headMatches = Boolean(
    cleanBase &&
      typeof targetHeadSha === 'string' &&
      targetHeadSha.trim().toLowerCase() === cleanBase.toLowerCase(),
  )

  if (blockers.length > 0) {
    return {
      ready: false,
      apply_strategy: null,
      blockers,
      checks: {
        appInstalled,
        baseCommitPresent: Boolean(baseCommitPresent),
        targetWorkingTreeDirty: Boolean(targetWorkingTreeDirty),
        headMatches,
      },
    }
  }

  const applyStrategy = targetWorkingTreeDirty
    ? {
        strategy: 'fresh_branch',
        suggested_branch: defaultTeleportBranch(chatId),
        isolate_worktree: true,
        reason:
          'Target working tree has uncommitted changes; apply on a fresh branch in an isolated worktree.',
      }
    : !headMatches
      ? {
          strategy: 'fresh_branch',
          suggested_branch: defaultTeleportBranch(chatId),
          isolate_worktree: false,
          reason:
            'Target HEAD differs from base commit; check out a fresh branch anchored at the base commit.',
        }
      : { strategy: 'in_place' }

  return {
    ready: true,
    apply_strategy: applyStrategy,
    blockers: [],
    checks: {
      appInstalled: true,
      baseCommitPresent: true,
      targetWorkingTreeDirty: Boolean(targetWorkingTreeDirty),
      headMatches,
    },
  }
}

export function needsDirtyBranchConsent(preflight) {
  return Boolean(
    preflight?.apply_strategy?.strategy === 'fresh_branch' &&
      preflight.apply_strategy.isolate_worktree,
  )
}

export function canProceedWithTeleport(
  preflight,
  { enabled = false, createBranchIfDirty = false, state = TELEPORT_STATES.active } = {},
) {
  if (!enabled) return { ok: true, reason: null }
  if (!acceptsTeleportInput(state)) {
    return { ok: false, reason: 'Source chat is already freezing or teleported out.' }
  }
  if (!preflight?.ready) {
    return {
      ok: false,
      reason: preflight?.blockers?.[0] ?? 'Target preflight check has not passed yet.',
    }
  }
  if (needsDirtyBranchConsent(preflight) && !createBranchIfDirty) {
    return {
      ok: false,
      reason:
        'Enable fresh-branch isolation so the target machine keeps its uncommitted changes untouched.',
    }
  }
  return { ok: true, reason: null }
}

/**
 * Privilege non-escalation check matching `resolve_child_mode` in
 * `openremote-cloud/src/orchestration.rs`.
 */
export function resolveChildMode(parentMode, peerAccess) {
  const parent = cleanString(parentMode).toLowerCase() || PARENT_MODES.ask
  const access = cleanString(peerAccess).toLowerCase() || PEER_ACCESS.read
  if (parent === PARENT_MODES.plan) {
    return {
      ok: false,
      mode: null,
      code: 'plan_cannot_launch',
      reason: 'Chats in plan mode cannot launch remote child chats.',
    }
  }
  if (access === PEER_ACCESS.read) {
    return {
      ok: false,
      mode: null,
      code: 'read_only_link',
      reason: 'This machine link is read-only and cannot launch remote child chats.',
    }
  }
  if (parent === PARENT_MODES.full && access === PEER_ACCESS.full) {
    return { ok: true, mode: 'full', code: null, reason: null }
  }
  return { ok: true, mode: 'ask', code: null, reason: null }
}

export function normalizeRemoteChild(raw) {
  if (!raw || typeof raw !== 'object') return null
  const machineName = cleanString(raw.machineName ?? raw.machine_name ?? raw.machine) || 'Remote machine'
  const rawStatus = cleanString(raw.status).toLowerCase()
  const status = ['running', 'waiting', 'done', 'error', 'frozen', 'idle'].includes(rawStatus)
    ? rawStatus
    : 'idle'
  const accessRaw = cleanString(raw.access).toLowerCase()
  const access = ['read', 'ask', 'full'].includes(accessRaw) ? accessRaw : 'ask'
  const childModeRaw = cleanString(raw.childMode ?? raw.child_mode).toLowerCase()
  const childMode = childModeRaw === 'full' ? 'full' : 'ask'
  const keyRotated = Boolean(raw.keyRotated ?? raw.key_rotated)
  const keyPinWarning = keyRotated
    ? cleanString(raw.keyPinWarning ?? raw.key_pin_warning) ||
      `Machine ${machineName}'s Noise key changed - re-approve it before delegating work.`
    : null

  return {
    chatId: cleanString(raw.chatId ?? raw.chat_id),
    deviceId: cleanString(raw.deviceId ?? raw.device_id),
    machineName,
    appId: cleanString(raw.appId ?? raw.harness_id ?? raw.harness),
    status,
    access,
    childMode,
    keyRotated,
    keyPinWarning,
  }
}

export function loadTeleportPrefs(storage = defaultStorage()) {
  if (!storage) return { createBranchIfDirty: true }
  try {
    const parsed = JSON.parse(storage.getItem(TELEPORT_PREFS_STORAGE_KEY) ?? '{}')
    return {
      createBranchIfDirty: parsed?.createBranchIfDirty !== false,
    }
  } catch {
    return { createBranchIfDirty: true }
  }
}

export function saveTeleportPrefs(prefs, storage = defaultStorage()) {
  if (!storage) return false
  try {
    storage.setItem(
      TELEPORT_PREFS_STORAGE_KEY,
      JSON.stringify({
        createBranchIfDirty: Boolean(prefs?.createBranchIfDirty),
      }),
    )
    return true
  } catch {
    return false
  }
}

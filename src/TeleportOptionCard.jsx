// Stitch-ready Session Teleport option card for MoveChatModal plus the compact
// RemoteChildBadge chip for cross-machine orchestration child chats.

import { useCallback, useMemo, useRef, useState } from 'react'
import {
  CheckCircle,
  Desktop,
  GitBranch,
  ShieldWarning,
  Warning,
  XCircle,
} from '@phosphor-icons/react'
import Toggle from './Toggle.jsx'
import { HarnessMark } from './brand-marks.jsx'
import { harnessLabel } from './harness-names.js'
import { errorCopy } from './error-copy.js'
import {
  TELEPORT_STATES,
  canProceedWithTeleport,
  loadTeleportPrefs,
  needsDirtyBranchConsent,
  normalizeRemoteChild,
  normalizeTeleportPreflight,
  saveTeleportPrefs,
  shortSha,
  teleportStateLabel,
} from './teleport-ui.js'
import './teleport-feed.css'

const STATUS_LABELS = {
  running: 'Running',
  waiting: 'Needs reply',
  done: 'Done',
  error: 'Error',
  frozen: 'Freezing',
  idle: 'Idle',
}

export default function TeleportOptionCard({
  enabled = false,
  onToggleEnabled = null,
  preflight = null,
  sourceState = TELEPORT_STATES.active,
  baseSha = null,
  appId = null,
  targetMachineName = null,
  createBranchIfDirty: controlledBranchOpt = undefined,
  onChangeCreateBranchIfDirty = null,
  onRunPreflight = null,
}) {
  const [localBranchOpt, setLocalBranchOpt] = useState(
    () => loadTeleportPrefs().createBranchIfDirty,
  )
  const branchOptRef = useRef(localBranchOpt)
  branchOptRef.current =
    typeof controlledBranchOpt === 'boolean' ? controlledBranchOpt : localBranchOpt

  const [checking, setChecking] = useState(false)
  const [error, setError] = useState(null)
  const [storageWarning, setStorageWarning] = useState(false)

  const createBranchIfDirty = branchOptRef.current
  const normalized = useMemo(
    () => (preflight ? normalizeTeleportPreflight(preflight) : null),
    [preflight],
  )
  const needsDirtyBranch = needsDirtyBranchConsent(normalized)
  const gate = useMemo(
    () =>
      canProceedWithTeleport(normalized, {
        enabled,
        createBranchIfDirty,
        state: sourceState,
      }),
    [normalized, enabled, createBranchIfDirty, sourceState],
  )

  const handleBranchOptChange = useCallback(
    (next) => {
      const val = Boolean(next)
      branchOptRef.current = val
      if (typeof controlledBranchOpt !== 'boolean') {
        setLocalBranchOpt(val)
        const saved = saveTeleportPrefs({ createBranchIfDirty: val })
        setStorageWarning(!saved)
      }
      onChangeCreateBranchIfDirty?.(val)
    },
    [controlledBranchOpt, onChangeCreateBranchIfDirty],
  )

  const handleRecheck = useCallback(async () => {
    if (typeof onRunPreflight !== 'function') return
    setChecking(true)
    setError(null)
    try {
      await onRunPreflight()
    } catch (err) {
      setError(errorCopy(err))
    } finally {
      setChecking(false)
    }
  }, [onRunPreflight])

  const appDisplay = appId ? harnessLabel(appId) : null
  const strategy = normalized?.apply_strategy ?? null

  return (
    <section className="tf-card" aria-label="Session teleport options">
      <div className="tf-card-top">
        <div className="tf-card-copy">
          <div className="tf-card-title-row">
            <span className="tf-card-title">Include uncommitted changes and live App state</span>
            {sourceState !== TELEPORT_STATES.active && (
              <span className="tf-chip is-accent">{teleportStateLabel(sourceState)}</span>
            )}
          </div>
          <p className="tf-hint">
            Packs tracked diffs, non-ignored untracked files, and App state with a SHA-256 check,
            then freezes this source chat so copies cannot diverge.
          </p>
        </div>
        <Toggle
          checked={Boolean(enabled)}
          onChange={() => onToggleEnabled?.(!enabled)}
          label="Include uncommitted changes and live App state"
        />
      </div>

      {enabled && (
        <div className="tf-card-body">
          <div className="tf-meta-row">
            {targetMachineName && (
              <span className="tf-chip pv">
                <Desktop size={11} aria-hidden="true" />
                {targetMachineName}
              </span>
            )}
            {appDisplay && (
              <span className="tf-chip">
                <HarnessMark harness={appId} size={12} />
                {appDisplay}
              </span>
            )}
            {baseSha && <span className="tf-chip tf-mono">base {shortSha(baseSha)}</span>}
            {typeof onRunPreflight === 'function' && (
              <button
                type="button"
                className="tf-btn tf-btn--xs tf-push-right"
                disabled={checking}
                onClick={handleRecheck}
              >
                {checking ? 'Checking...' : 'Re-check target'}
              </button>
            )}
          </div>

          {error && (
            <p className="tf-error" role="alert">
              {error}
            </p>
          )}
          {storageWarning && (
            <p className="tf-notice" role="status">
              Could not remember branch isolation preference in local storage.
            </p>
          )}

          {normalized ? (
            <ul className="tf-check-list" aria-label="Target preflight checks">
              <li className="tf-check-item">
                {normalized.checks.appInstalled === false ? (
                  <XCircle size={14} className="tf-tone-danger" aria-hidden="true" />
                ) : (
                  <CheckCircle size={14} className="tf-tone-ok" aria-hidden="true" />
                )}
                <span>
                  {normalized.checks.appInstalled === false
                    ? `${appDisplay || 'Required App'} is not installed on the target machine`
                    : `${appDisplay || 'Required App'} is available on the target machine`}
                </span>
              </li>

              <li className="tf-check-item">
                {normalized.checks.baseCommitPresent === false ? (
                  <XCircle size={14} className="tf-tone-danger" aria-hidden="true" />
                ) : (
                  <CheckCircle size={14} className="tf-tone-ok" aria-hidden="true" />
                )}
                <span>
                  {normalized.checks.baseCommitPresent === false
                    ? 'Base commit is missing on target - run git fetch first'
                    : strategy?.strategy === 'in_place'
                      ? 'Base commit matches target HEAD (applies cleanly in place)'
                      : 'Base commit is present in target repository'}
                </span>
              </li>

              {strategy?.strategy === 'fresh_branch' && (
                <li className="tf-check-item">
                  <Warning size={14} className="tf-tone-accent" aria-hidden="true" />
                  <span>
                    {strategy.reason}{' '}
                    <code className="tf-inline-code">{strategy.suggested_branch}</code>
                  </span>
                </li>
              )}
            </ul>
          ) : (
            <p className="tf-hint">Run preflight to verify target App and base commit readiness.</p>
          )}

          {normalized?.blockers?.length > 0 && (
            <div className="tf-error" role="alert">
              {normalized.blockers.map((blocker) => (
                <div key={blocker}>{blocker}</div>
              ))}
            </div>
          )}

          {needsDirtyBranch && (
            <div className="tf-isolation-box">
              <div className="tf-isolation-copy">
                <span className="tf-isolation-title">
                  <GitBranch size={13} aria-hidden="true" />
                  Isolate dirty target in a fresh branch worktree
                </span>
                <span className="tf-hint">
                  Sets <code>create_branch_if_dirty</code> so uncommitted files on the target stay
                  untouched.
                </span>
              </div>
              <Toggle
                checked={createBranchIfDirty}
                onChange={() => handleBranchOptChange(!createBranchIfDirty)}
                label="Isolate dirty target in a fresh branch worktree"
              />
            </div>
          )}

          {!gate.ok && gate.reason && (
            <p className="tf-notice" role="status">
              {gate.reason}
            </p>
          )}
        </div>
      )}
    </section>
  )
}

export function RemoteChildBadge({
  child,
  onOpenChild = null,
  onReapproveKey = null,
}) {
  const item = useMemo(() => normalizeRemoteChild(child), [child])
  if (!item) return null

  const statusText = STATUS_LABELS[item.status] ?? 'Idle'

  return (
    <span
      className={`tf-child-wrap${item.keyRotated ? ' is-key-warning' : ''}`}
      data-remote-status={item.status}
    >
      <button
        type="button"
        className="tf-child-chip"
        disabled={typeof onOpenChild !== 'function'}
        onClick={() => onOpenChild?.(item)}
        title={
          item.keyPinWarning ??
          `${item.machineName} - ${statusText} (${item.childMode} mode)`
        }
      >
        <span className={`tf-dot is-${item.status}`} aria-hidden="true" />
        <Desktop size={12} aria-hidden="true" />
        <span className="tf-child-machine pv">{item.machineName}</span>
        {item.appId && <HarnessMark harness={item.appId} size={11} />}
        <span className="tf-child-status">{statusText}</span>
        {item.keyRotated && (
          <span className="tf-key-pill" role="status">
            <ShieldWarning size={11} aria-hidden="true" />
            Noise key changed
          </span>
        )}
      </button>

      {item.keyRotated && typeof onReapproveKey === 'function' && (
        <button
          type="button"
          className="tf-btn tf-btn--danger tf-btn--xs"
          onClick={() => onReapproveKey(item)}
        >
          Re-approve key
        </button>
      )}
    </span>
  )
}

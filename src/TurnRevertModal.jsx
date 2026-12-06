// Modal for reverting a local git working tree to a recorded per-turn shadow
// snapshot, with optional transcript rewind (`files_only` vs `files_and_rewind`)
// and explicit armed confirmation on `409 dirty_since_turn` conflicts.

import { useEffect, useMemo, useRef, useState } from 'react'
import {
  ArrowCounterClockwise,
  CaretDown,
  CheckCircle,
  GitBranch,
  Warning,
  X,
} from '@phosphor-icons/react'
import PickerMenu from './PickerMenu.jsx'
import { useDialog } from './dialog-focus.js'
import { errorCopy } from './error-copy.js'
import { relativeTime } from './relative-time.js'
import { armRow, clearRow, rowIsArmed } from './row-confirm.js'
import {
  REVERT_MODES,
  canRevertTurn,
  listTurnSnapshots,
  promptPreviewForTurn,
  revertTurn,
  shortSha,
  sortTurnSnapshots,
} from './turn-revert.js'
import { useBack } from './use-back.js'
import './devices.css'
import './rewind-sidechat.css'

const ARM_FORCE_KEY = 'force-revert'

function formatSnapshotTime(ms) {
  if (!ms || !Number.isFinite(ms) || ms <= 0) return null
  return relativeTime(ms)
}

export default function TurnRevertModal({
  open = true,
  chat = null,
  api = null,
  thisDevice = null,
  initialTurn = null,
  initialSnapshots = null,
  onReverted = null,
  onClose,
}) {
  const panelRef = useRef(null)
  const turnBtnRef = useRef(null)

  const [snapshots, setSnapshots] = useState(() =>
    Array.isArray(initialSnapshots) ? sortTurnSnapshots(initialSnapshots) : [],
  )
  const [loading, setLoading] = useState(false)
  const [loadError, setLoadError] = useState(null)
  const [selectedTurn, setSelectedTurn] = useState(initialTurn)
  const [mode, setMode] = useState('files_only')
  const [pickerOpen, setPickerOpen] = useState(false)
  const [busy, setBusy] = useState(false)
  const [submitError, setSubmitError] = useState(null)
  const [conflict, setConflict] = useState(null)
  const [armedForce, setArmedForce] = useState(null)
  const [report, setReport] = useState(null)

  // Fetch recorded turn snapshots whenever the dialog opens on a chat.
  useEffect(() => {
    if (!open || !chat?.id) return undefined
    setPickerOpen(false)
    setSubmitError(null)
    setConflict(null)
    setArmedForce(clearRow())
    setReport(null)
    setMode('files_only')

    if (Array.isArray(initialSnapshots)) {
      const sorted = sortTurnSnapshots(initialSnapshots)
      setSnapshots(sorted)
      setSelectedTurn(
        initialTurn != null && sorted.some((s) => s.turn === initialTurn)
          ? initialTurn
          : sorted[0]?.turn ?? null,
      )
      setLoading(false)
      setLoadError(null)
      return undefined
    }

    if (!api) {
      setSnapshots([])
      setSelectedTurn(null)
      setLoading(false)
      setLoadError('The daemon connection is not ready yet.')
      return undefined
    }

    const controller = new AbortController()
    setLoading(true)
    setLoadError(null)
    listTurnSnapshots(api, chat.id, { signal: controller.signal })
      .then((res) => {
        if (controller.signal.aborted) return
        setSnapshots(res.snapshots)
        setSelectedTurn(
          initialTurn != null && res.snapshots.some((s) => s.turn === initialTurn)
            ? initialTurn
            : res.snapshots[0]?.turn ?? null,
        )
        setLoading(false)
      })
      .catch((err) => {
        if (controller.signal.aborted) return
        setSnapshots([])
        setSelectedTurn(null)
        setLoading(false)
        setLoadError(errorCopy(err))
      })

    return () => controller.abort()
  }, [open, chat?.id, api, initialTurn, initialSnapshots])

  useBack(open, onClose)
  useDialog(panelRef, onClose, { open, esc: !pickerOpen })

  const activeSnapshot = useMemo(
    () => snapshots.find((item) => item.turn === selectedTurn) ?? snapshots[0] ?? null,
    [snapshots, selectedTurn],
  )

  const pickerItems = useMemo(
    () =>
      snapshots.map((snap) => {
        const preview = promptPreviewForTurn(chat, snap.turn)
        const when = formatSnapshotTime(snap.created_at)
        const parts = [preview, when, `tree ${shortSha(snap.pre_turn_tree_sha)}`].filter(Boolean)
        return {
          id: String(snap.turn),
          name: `Turn ${snap.turn}`,
          detail: parts.join(' - '),
        }
      }),
    [snapshots, chat],
  )

  if (!open || !chat) return null

  const filesOnlyGuard = canRevertTurn(chat, { mode: 'files_only', thisDevice, snapshot: activeSnapshot })
  const rewindGuard = canRevertTurn(chat, { mode: 'files_and_rewind', thisDevice, snapshot: activeSnapshot })
  const selectedGuard = mode === 'files_and_rewind' ? rewindGuard : filesOnlyGuard
  const forceArmed = rowIsArmed(armedForce, ARM_FORCE_KEY)

  const anchorFor = (ref) => {
    const rect = ref.current?.getBoundingClientRect()
    return rect ? { left: rect.left, top: rect.bottom + 4 } : null
  }

  const runRevert = async (force = false) => {
    if (!activeSnapshot || !selectedGuard.allowed || busy) return
    setBusy(true)
    setSubmitError(null)
    if (!force) {
      setConflict(null)
      setArmedForce(clearRow())
    }
    try {
      const outcome = await revertTurn(api, chat.id, activeSnapshot.turn, { mode, force })
      if (!outcome.ok && outcome.conflict) {
        setConflict(outcome.conflict)
        setArmedForce(clearRow())
        setBusy(false)
        return
      }
      setConflict(null)
      setArmedForce(clearRow())
      setReport(outcome.result)
      setBusy(false)
      onReverted?.(outcome.result)
    } catch (err) {
      setSubmitError(errorCopy(err))
      setBusy(false)
    }
  }

  const title = chat.title ?? 'this chat'
  const activePreview = activeSnapshot ? promptPreviewForTurn(chat, activeSnapshot.turn) : null
  const activeWhen = activeSnapshot ? formatSnapshotTime(activeSnapshot.created_at) : null

  return (
    <div
      className="dv-modal-backdrop"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose()
      }}
    >
      <div
        ref={panelRef}
        className="dv-modal rw-modal"
        role="dialog"
        aria-modal="true"
        aria-label={`Revert turn in ${title}`}
        tabIndex={-1}
      >
        <div className="dv-modal-head">
          <h2 className="dv-modal-title">Revert to a turn snapshot</h2>
          <button type="button" className="dv-modal-close" onClick={onClose} title="Close">
            <X size={14} weight="bold" />
          </button>
        </div>

        <p className="dv-modal-hint">
          Restores files in <span className="pv">{title}</span>&apos;s repository using the shadow
          git tree saved before that turn. Your staged index, branches, and git log stay untouched.
        </p>

        {loadError && (
          <p className="rw-error" role="alert">
            {loadError}
          </p>
        )}

        {submitError && (
          <p className="rw-error" role="alert">
            {submitError}
          </p>
        )}

        {!filesOnlyGuard.allowed && snapshots.length > 0 && (
          <div className="rw-notice" role="status">
            <Warning size={14} aria-hidden="true" />
            <span>{filesOnlyGuard.reason}</span>
          </div>
        )}

        {loading ? (
          <p className="rw-empty">Loading recorded turn snapshots...</p>
        ) : snapshots.length === 0 ? (
          <p className="rw-empty">
            No turn snapshots are recorded for this chat yet. Snapshots are captured automatically
            before each turn in a git project folder on this computer.
          </p>
        ) : report ? (
          <section className="rw-result" role="status" aria-label="Revert completed">
            <div className="rw-result-head">
              <CheckCircle size={16} weight="fill" aria-hidden="true" />
              <strong>Reverted to before Turn {report.turn}</strong>
            </div>
            <p className="rw-result-copy">
              {report.already_clean
                ? 'The working tree already matched that pre-turn snapshot.'
                : `Restored ${report.restored_paths?.length ?? 0} ${
                    (report.restored_paths?.length ?? 0) === 1 ? 'file' : 'files'
                  } and removed ${report.removed_paths?.length ?? 0} untracked ${
                    (report.removed_paths?.length ?? 0) === 1 ? 'file' : 'files'
                  }.`}
              {report.rewound
                ? ` Rewound ${report.removed_events ?? 0} transcript ${
                    (report.removed_events ?? 0) === 1 ? 'event' : 'events'
                  }.`
                : ''}
            </p>
            <div className="rw-foot">
              <button type="button" className="rw-btn rw-btn--primary" onClick={onClose}>
                Done
              </button>
            </div>
          </section>
        ) : (
          <div className="rw-body">
            <div className="rw-field">
              <span className="rw-label">Snapshot turn</span>
              <button
                ref={turnBtnRef}
                type="button"
                className="dv-select"
                data-picker="revert-turn"
                aria-haspopup="listbox"
                aria-expanded={pickerOpen}
                onClick={() => setPickerOpen((openNow) => !openNow)}
              >
                <span className="rw-select-copy">
                  <GitBranch size={13} aria-hidden="true" />
                  <span>Turn {activeSnapshot?.turn}</span>
                  {activeWhen && <span className="rw-select-sub">{activeWhen}</span>}
                </span>
                <CaretDown size={12} aria-hidden="true" />
              </button>
              {activeSnapshot && (
                <div className="rw-snap-meta">
                  <span className="rw-mono">pre {shortSha(activeSnapshot.pre_turn_tree_sha)}</span>
                  {activeSnapshot.post_turn_tree_sha && (
                    <span className="rw-mono">
                      post {shortSha(activeSnapshot.post_turn_tree_sha)}
                    </span>
                  )}
                  {activePreview && <span className="rw-snap-prompt pv">{activePreview}</span>}
                </div>
              )}
            </div>

            <div className="rw-field">
              <span className="rw-label">Revert scope</span>
              <div className="rw-mode-grid" role="radiogroup" aria-label="Revert scope">
                {REVERT_MODES.map((entry) => {
                  const guard = entry.id === 'files_and_rewind' ? rewindGuard : filesOnlyGuard
                  const disabled = !guard.allowed && entry.id === 'files_and_rewind' && filesOnlyGuard.allowed
                  const selected = mode === entry.id
                  return (
                    <button
                      key={entry.id}
                      type="button"
                      role="radio"
                      aria-checked={selected}
                      disabled={disabled}
                      className={`rw-mode-card${selected ? ' is-selected' : ''}`}
                      onClick={() => {
                        setMode(entry.id)
                        setConflict(null)
                        setArmedForce(clearRow())
                      }}
                    >
                      <strong>{entry.label}</strong>
                      <span>{disabled ? guard.reason : entry.note}</span>
                    </button>
                  )
                })}
              </div>
            </div>

            {conflict && (
              <section className="rw-conflict" role="alert" aria-label="Local working tree conflict">
                <header className="rw-conflict-head">
                  <Warning size={15} aria-hidden="true" />
                  <div>
                    <strong>Working tree changed after Turn {conflict.turn ?? activeSnapshot?.turn}</strong>
                    <p>
                      Reverting now will overwrite newer local changes in{' '}
                      {conflict.modified_paths.length}{' '}
                      {conflict.modified_paths.length === 1 ? 'path' : 'paths'}.
                    </p>
                  </div>
                </header>

                {conflict.modified_paths.length > 0 && (
                  <ul className="rw-conflict-paths" aria-label="Modified paths">
                    {conflict.modified_paths.map((filePath) => (
                      <li key={filePath} className="pv">
                        <code>{filePath}</code>
                      </li>
                    ))}
                  </ul>
                )}

                <div className="rw-conflict-actions">
                  {forceArmed ? (
                    <>
                      <button
                        type="button"
                        className="rw-btn"
                        disabled={busy}
                        onClick={() => setArmedForce(clearRow())}
                      >
                        Keep local edits
                      </button>
                      <button
                        type="button"
                        className="rw-btn rw-btn--danger"
                        autoFocus
                        disabled={busy}
                        onKeyDown={(e) => {
                          if (e.key === 'Escape') {
                            e.preventDefault()
                            e.stopPropagation()
                            setArmedForce(clearRow())
                          }
                        }}
                        onClick={() => runRevert(true)}
                      >
                        {busy ? 'Reverting...' : 'Confirm overwrite and revert'}
                      </button>
                    </>
                  ) : (
                    <button
                      type="button"
                      className="rw-btn rw-btn--danger"
                      disabled={busy}
                      onClick={() => setArmedForce(armRow(armedForce, ARM_FORCE_KEY))}
                    >
                      Override local edits and revert
                    </button>
                  )}
                </div>
              </section>
            )}

            <footer className="rw-foot">
              <button type="button" className="rw-btn" onClick={onClose}>
                Cancel
              </button>
              <button
                type="button"
                className="rw-btn rw-btn--primary"
                disabled={busy || !selectedGuard.allowed || Boolean(conflict)}
                onClick={() => runRevert(false)}
              >
                <ArrowCounterClockwise size={13} weight="bold" aria-hidden="true" />
                {busy
                  ? 'Reverting...'
                  : mode === 'files_and_rewind'
                    ? 'Revert files and rewind chat'
                    : 'Revert files only'}
              </button>
            </footer>
          </div>
        )}

        {pickerOpen && (
          <PickerMenu
            label="Choose turn snapshot"
            searchPlaceholder="Filter turns..."
            wide
            items={pickerItems}
            selectedId={activeSnapshot ? String(activeSnapshot.turn) : null}
            anchor={anchorFor(turnBtnRef)}
            opener={turnBtnRef.current}
            onChoose={(item) => {
              setSelectedTurn(Number(item.id))
              setConflict(null)
              setArmedForce(clearRow())
              setPickerOpen(false)
            }}
            onClose={() => setPickerOpen(false)}
          />
        )}
      </div>
    </div>
  )
}

// Bot configuration modal in the shared `dv-modal` family:
//   - Identity & SOUL.md (App picker, approval policy, schedules, SOUL.md)
//   - MEMORY.md (memory_mode toggle + pre-write snapshot Undo history drawer)
//   - Connectors (7 typed configs using OS keychain reference ids only)
//   - Who can ask (fail-closed per-connector ACL allowlists + live tester)
//   - Import (secret-stripping Orca / PandaCode / OpenClaw / Markdown preview)

import { useEffect, useMemo, useRef, useState } from 'react'
import {
  ArrowCounterClockwise,
  Brain,
  CaretDown,
  FileText,
  FolderOpen,
  Lock,
  Plugs,
  Plus,
  ShieldCheck,
  TrashSimple,
  UploadSimple,
  Warning,
  X,
} from '@phosphor-icons/react'
import PickerMenu from './PickerMenu.jsx'
import Toggle from './Toggle.jsx'
import { HarnessMark } from './brand-marks.jsx'
import {
  CONNECTOR_SPECS,
  IMPORT_LAYOUT_LABELS,
  MEMORY_MODES,
  PERMISSION_MODES,
  SCHEMA_VERSION,
  aclOwnerHint,
  addOwnerIdentity,
  checkBotAccess,
  cleanConnector,
  connectorLabel,
  connectorSpec,
  createConnectorAcl,
  formatBytes,
  listMemorySnapshots,
  normalizeHandle,
  parseTokenList,
  permissionModeLabel,
  previewBotImport,
  recordMemoryWrite,
  removeConnectorAcl,
  removeOwnerIdentity,
  requiresExternalExposureWarning,
  restoreMemorySnapshot,
  undoMemory,
  upsertConnectorAcl,
  validateBotId,
  validateConnector,
  validateConnectorsConfig,
  validateKeychainRef,
} from './bots.js'
import { useDialog } from './dialog-focus.js'
import { errorCopy } from './error-copy.js'
import { harnessLabel } from './harness-names.js'
import { useBack } from './use-back.js'
import './devices.css'

const TABS = [
  { id: 'soul', label: 'SOUL.md', Icon: FileText },
  { id: 'memory', label: 'MEMORY.md', Icon: Brain },
  { id: 'connectors', label: 'Connectors', Icon: Plugs },
  { id: 'acl', label: 'Who can ask', Icon: Lock },
  { id: 'import', label: 'Import', Icon: UploadSimple },
]

function cloneBundle(bundle) {
  return JSON.parse(JSON.stringify(bundle))
}

function joinList(list) {
  return Array.isArray(list) ? list.join(', ') : ''
}

export default function BotEditorModal({
  open = true,
  initialBot,
  initialTab = 'soul',
  isNew = false,
  existingIds = [],
  harnesses = [],
  availableApps = [],
  onSave,
  onImportComplete = null,
  onClose,
}) {
  const panelRef = useRef(null)
  const appBtnRef = useRef(null)
  const permBtnRef = useRef(null)
  const addConnBtnRef = useRef(null)
  const ownerConnBtnRef = useRef(null)
  const addAclBtnRef = useRef(null)
  const testConnBtnRef = useRef(null)
  const folderInputRef = useRef(null)
  const filesInputRef = useRef(null)

  const [tab, setTab] = useState(initialTab)
  const [draft, setDraft] = useState(() => (initialBot ? cloneBundle(initialBot) : null))
  const [originalMemory, setOriginalMemory] = useState(() => initialBot?.memory_md ?? '')
  const [picker, setPicker] = useState(null)
  const [error, setError] = useState(null)
  const [saving, setSaving] = useState(false)
  const [historyOpen, setHistoryOpen] = useState(false)
  const [expandedSnap, setExpandedSnap] = useState(null)

  // ACL quick inputs and live access checker state.
  const [ownerConn, setOwnerConn] = useState('github')
  const [ownerReqId, setOwnerReqId] = useState('')
  const [testReq, setTestReq] = useState({ connector: 'github', requester_id: '', channel_id: '', event: '' })

  // Import tab state.
  const [importPreview, setImportPreview] = useState(null)
  const [importPasteSoul, setImportPasteSoul] = useState('')
  const [importPasteManifest, setImportPasteManifest] = useState('')

  useEffect(() => {
    if (!open || !initialBot) return
    setDraft(cloneBundle(initialBot))
    setOriginalMemory(initialBot.memory_md ?? '')
    setTab(initialTab || 'soul')
    setPicker(null)
    setError(null)
    setSaving(false)
    setHistoryOpen(false)
    setExpandedSnap(null)
    setImportPreview(null)
  }, [open, initialBot, initialTab])

  // Keep Escape handling strictly inside the shared dialog layer stack.
  useBack(open, onClose)
  useDialog(panelRef, onClose, { open, esc: !picker })

  const snapshots = useMemo(() => listMemorySnapshots(draft?.memory_history), [draft?.memory_history])
  const appChoices = useMemo(() => {
    const list = availableApps.length > 0 ? availableApps : harnesses
    const items = list.map((app) => ({
      id: typeof app === 'string' ? app : app.id,
      name: harnessLabel(app, harnesses) || (typeof app === 'string' ? app : app.id),
    }))
    if (draft?.config?.harness_id && !items.some((item) => item.id === draft.config.harness_id)) {
      items.unshift({
        id: draft.config.harness_id,
        name: harnessLabel(draft.config.harness_id, harnesses) || draft.config.harness_id,
      })
    }
    if (items.length === 0) items.push({ id: 'claude', name: 'Claude Code' })
    return items
  }, [availableApps, harnesses, draft?.config?.harness_id])

  const testResult = useMemo(() => {
    if (!draft) return null
    return checkBotAccess(draft.acl, {
      connector: testReq.connector,
      requester_id: testReq.requester_id,
      channel_id: testReq.channel_id.trim() || null,
      event: testReq.event.trim() || null,
    })
  }, [draft, testReq])

  if (!open || !draft) return null

  const updateConfig = (patch) => {
    setError(null)
    setDraft({ ...draft, config: { ...draft.config, ...patch } })
  }

  const updateConnectors = (nextList) => {
    setError(null)
    setDraft({ ...draft, connectors: { version: SCHEMA_VERSION, connectors: nextList } })
  }

  const updateAcl = (nextAcl) => {
    setError(null)
    setDraft({ ...draft, acl: nextAcl })
  }

  const anchorFor = (ref) => {
    const rect = ref.current?.getBoundingClientRect()
    return rect ? { left: rect.left, top: rect.bottom + 4 } : null
  }

  const handleSave = async () => {
    const id = String(draft.config.id ?? '').trim()
    const idErr = validateBotId(id)
    if (idErr) {
      setTab('soul')
      setError(idErr)
      return
    }
    if (isNew && existingIds.includes(id)) {
      setTab('soul')
      setError(`A bot with id '${id}' already exists. Pick a different id.`)
      return
    }
    const name = String(draft.config.name ?? '').trim()
    if (!name) {
      setTab('soul')
      setError('Give this bot a display name.')
      return
    }
    const handleRes = normalizeHandle(draft.config.handle)
    if (!handleRes.ok) {
      setTab('soul')
      setError(handleRes.error)
      return
    }

    const cleanedConnectors = (draft.connectors?.connectors ?? []).map(cleanConnector).filter(Boolean)
    const connErr = validateConnectorsConfig({ version: SCHEMA_VERSION, connectors: cleanedConnectors })
    if (connErr) {
      setTab('connectors')
      setError(connErr)
      return
    }

    // Record a pre-write snapshot inside MEMORY.history whenever MEMORY.md changed.
    let prepared = {
      ...draft,
      config: {
        ...draft.config,
        id,
        name,
        handle: handleRes.value,
        avatar: draft.config.avatar?.trim() || name.slice(0, 2).toUpperCase(),
        owner_name: draft.config.owner_name?.trim() || null,
        look_around_cron: draft.config.look_around_cron?.trim() || null,
        memory_upkeep_cron: draft.config.memory_upkeep_cron?.trim() || null,
      },
      connectors: { version: SCHEMA_VERSION, connectors: cleanedConnectors },
    }
    if (!isNew && prepared.memory_md !== originalMemory) {
      prepared = recordMemoryWrite({ ...prepared, memory_md: originalMemory }, prepared.memory_md)
    }

    setSaving(true)
    setError(null)
    try {
      await onSave(prepared)
      onClose()
    } catch (err) {
      setError(errorCopy(err))
      setSaving(false)
    }
  }

  const handleUndoInModal = () => {
    const res = undoMemory(draft)
    if (!res) return
    setDraft(res.bundle)
    setOriginalMemory(res.bundle.memory_md)
  }

  const handleRestoreInModal = (snapshotId) => {
    const res = restoreMemorySnapshot(draft, snapshotId)
    if (!res) return
    setDraft(res.bundle)
    setOriginalMemory(res.bundle.memory_md)
  }

  const handleFilesSelected = async (fileList) => {
    const picked = [...(fileList ?? [])]
    if (!picked.length) return
    const loaded = []
    for (const file of picked) {
      const relativePath = file.webkitRelativePath || file.name
      // Avoid reading binary or oversized files into memory; previewBotImport still reports them.
      let content = ''
      if (file.size <= 2 * 1024 * 1024) {
        try {
          content = await file.text()
        } catch {
          content = ''
        }
      }
      loaded.push({ relativePath, content, size: file.size })
    }
    setImportPreview(
      previewBotImport(loaded, {
        harnessId: draft.config.harness_id,
        ownerName: draft.config.owner_name,
        existingIds,
      }),
    )
  }

  const handlePreviewPaste = () => {
    const files = []
    if (importPasteSoul.trim()) files.push({ relativePath: 'SOUL.md', content: importPasteSoul })
    if (importPasteManifest.trim()) files.push({ relativePath: 'bot.json', content: importPasteManifest })
    setImportPreview(
      previewBotImport(files, {
        folderName: draft.config.name || 'imported-bot',
        harnessId: draft.config.harness_id,
        ownerName: draft.config.owner_name,
        existingIds,
      }),
    )
  }

  const applyImportAsNew = async () => {
    if (!importPreview?.ok || !importPreview.bundle) return
    if (onImportComplete) {
      setSaving(true)
      setError(null)
      try {
        await onImportComplete(importPreview.bundle)
        onClose()
      } catch (err) {
        setError(errorCopy(err))
        setSaving(false)
      }
      return
    }
    setDraft(cloneBundle(importPreview.bundle))
    setTab('soul')
  }

  const connectorList = draft.connectors?.connectors ?? []
  const aclRules = draft.acl?.rules ?? []
  const existingAclKinds = new Set(aclRules.map((rule) => rule.connector))
  const addableAclSpecs = CONNECTOR_SPECS.filter((spec) => !existingAclKinds.has(spec.kind))

  return (
    <div
      className="dv-modal-backdrop"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose()
      }}
    >
      <div
        ref={panelRef}
        className="dv-modal bt-modal"
        role="dialog"
        aria-modal="true"
        aria-label={isNew ? 'Create bot' : `Configure ${draft.config.name}`}
        tabIndex={-1}
      >
        <div className="dv-modal-head">
          <h2 className="dv-modal-title">
            {tab === 'import' && isNew
              ? 'Import bot folder'
              : isNew
                ? 'New bot draft'
                : `Configure ${draft.config.name}`}
          </h2>
          <button type="button" className="dv-modal-close" onClick={onClose} title="Close">
            <X size={14} weight="bold" />
          </button>
        </div>

        <p className="dv-modal-hint">
          Plain Markdown persona and memory, OS keychain references only, and fail-closed access
          rules matching this computer&apos;s bot store.
        </p>

        <div className="bt-modal-tabs" role="tablist" aria-label="Bot settings sections">
          {TABS.map(({ id, label, Icon }) => (
            <button
              key={id}
              type="button"
              role="tab"
              aria-selected={tab === id}
              className={`bt-tab${tab === id ? ' is-active' : ''}`}
              onClick={() => {
                setPicker(null)
                setTab(id)
              }}
            >
              <Icon size={13} aria-hidden="true" />
              {label}
            </button>
          ))}
        </div>

        {error && (
          <p className="bt-modal-error" role="alert">
            {error}
          </p>
        )}

        <div className="bt-modal-body">
          {tab === 'soul' && (
            <div className="bt-form-stack">
              <div className="bt-form-grid">
                <label className="bt-field">
                  <span>Display name</span>
                  <input
                    type="text"
                    value={draft.config.name}
                    onChange={(e) => updateConfig({ name: e.target.value })}
                    placeholder="PR Reviewer"
                  />
                </label>
                <label className="bt-field">
                  <span>Handle (@mention)</span>
                  <input
                    type="text"
                    className="bt-mono-input"
                    value={draft.config.handle}
                    onChange={(e) => updateConfig({ handle: e.target.value })}
                    placeholder="pr-reviewer"
                  />
                </label>
                <label className="bt-field">
                  <span>Folder id</span>
                  <input
                    type="text"
                    className="bt-mono-input"
                    value={draft.config.id}
                    disabled={!isNew}
                    onChange={(e) => updateConfig({ id: e.target.value.toLowerCase() })}
                    placeholder="pr-reviewer"
                  />
                </label>
                <label className="bt-field">
                  <span>Monogram (2 chars)</span>
                  <input
                    type="text"
                    maxLength={4}
                    className="bt-mono-input"
                    value={draft.config.avatar ?? ''}
                    onChange={(e) => updateConfig({ avatar: e.target.value })}
                    placeholder="PR"
                  />
                </label>
              </div>

              <div className="bt-form-grid">
                <div className="bt-field">
                  <span>App</span>
                  <button
                    ref={appBtnRef}
                    type="button"
                    className="dv-select"
                    data-picker="bot-app"
                    aria-haspopup="listbox"
                    aria-expanded={picker === 'app'}
                    onClick={() => setPicker(picker === 'app' ? null : 'app')}
                  >
                    <span className="bt-select-val">
                      <HarnessMark harness={draft.config.harness_id} size={14} />
                      {harnessLabel(draft.config.harness_id, harnesses) || draft.config.harness_id}
                    </span>
                    <CaretDown size={12} aria-hidden="true" />
                  </button>
                </div>

                <div className="bt-field">
                  <span>Approval policy</span>
                  <button
                    ref={permBtnRef}
                    type="button"
                    className="dv-select"
                    data-picker="bot-perm"
                    aria-haspopup="listbox"
                    aria-expanded={picker === 'perm'}
                    onClick={() => setPicker(picker === 'perm' ? null : 'perm')}
                  >
                    <span>{permissionModeLabel(draft.config.permission_mode)}</span>
                    <CaretDown size={12} aria-hidden="true" />
                  </button>
                </div>
              </div>

              {requiresExternalExposureWarning(draft.config.permission_mode) && (
                <div className="bt-alert" role="alert">
                  <Warning size={14} aria-hidden="true" />
                  <span>
                    Full access exposes broad tool rights. Keep external connectors tightly
                    restricted under &quot;Who can ask&quot;. Safety Guard still blocks high-risk
                    commands and lasting-only prompts.
                  </span>
                </div>
              )}

              <div className="bt-form-grid">
                <label className="bt-field">
                  <span>Look-around cron (read-only)</span>
                  <input
                    type="text"
                    className="bt-mono-input"
                    value={draft.config.look_around_cron ?? ''}
                    onChange={(e) => updateConfig({ look_around_cron: e.target.value })}
                    placeholder="0 */4 * * 1-5"
                  />
                </label>
                <label className="bt-field">
                  <span>Memory upkeep cron (tool-free)</span>
                  <input
                    type="text"
                    className="bt-mono-input"
                    value={draft.config.memory_upkeep_cron ?? ''}
                    onChange={(e) => updateConfig({ memory_upkeep_cron: e.target.value })}
                    placeholder="0 3 * * *"
                  />
                </label>
              </div>

              <label className="bt-field">
                <span>SOUL.md</span>
                <textarea
                  className="bt-md-editor"
                  rows={10}
                  value={draft.soul_md}
                  onChange={(e) => setDraft({ ...draft, soul_md: e.target.value })}
                  placeholder="# Bot Name&#10;&#10;## Role&#10;Define goals, boundaries, and escalation rules..."
                  spellCheck={false}
                />
              </label>
            </div>
          )}

          {tab === 'memory' && (
            <div className="bt-form-stack">
              <div className="bt-mode-group" role="radiogroup" aria-label="Memory mode">
                {MEMORY_MODES.map((entry) => {
                  const selected = draft.config.memory_mode === entry.id
                  return (
                    <button
                      key={entry.id}
                      type="button"
                      role="radio"
                      aria-checked={selected}
                      className={`bt-mode-card${selected ? ' is-selected' : ''}`}
                      onClick={() => updateConfig({ memory_mode: entry.id })}
                    >
                      <strong>{entry.label}</strong>
                      <span>{entry.note}</span>
                    </button>
                  )
                })}
              </div>

              {draft.config.memory_mode === 'harness_native' && (
                <p className="bt-notice">
                  MEMORY.md is omitted from the bot brief while App native memory is active so
                  OpenRemote does not fight the App&apos;s own auto-memory. Existing notes stay
                  preserved on disk.
                </p>
              )}

              <div className="bt-mem-toolbar">
                <span className="bt-field-label">MEMORY.md</span>
                <div className="bt-mem-actions">
                  <button
                    type="button"
                    className="bt-mini-btn"
                    disabled={snapshots.length === 0}
                    onClick={handleUndoInModal}
                    title={
                      snapshots.length > 0
                        ? `Restore ${snapshots[0].id}`
                        : 'No pre-write snapshot yet'
                    }
                  >
                    <ArrowCounterClockwise size={11} aria-hidden="true" />
                    1-click Undo
                  </button>
                  <button
                    type="button"
                    className={`bt-mini-btn${historyOpen ? ' is-active' : ''}`}
                    aria-expanded={historyOpen}
                    onClick={() => setHistoryOpen((openNow) => !openNow)}
                  >
                    History ({snapshots.length})
                  </button>
                </div>
              </div>

              <textarea
                className="bt-md-editor"
                rows={10}
                value={draft.memory_md}
                aria-label="MEMORY.md editor"
                onChange={(e) => setDraft({ ...draft, memory_md: e.target.value })}
                placeholder="# Memory&#10;&#10;- Durable conventions and high-risk areas..."
                spellCheck={false}
              />

              {historyOpen && (
                <section className="bt-history-drawer" aria-label="Memory snapshot history">
                  <header>
                    <strong>MEMORY.history snapshots</strong>
                    <span>Newest first - restoring also keeps a snapshot of the replaced text.</span>
                  </header>
                  {snapshots.length === 0 ? (
                    <p className="bt-empty-panel">
                      No snapshots yet. Every saved edit to MEMORY.md writes a pre-write snapshot
                      here automatically.
                    </p>
                  ) : (
                    <ul className="bt-history-list">
                      {snapshots.map((snap) => {
                        const openSnap = expandedSnap === snap.id
                        return (
                          <li key={snap.id} className="bt-history-item">
                            <div className="bt-history-row">
                              <button
                                type="button"
                                className="bt-history-id"
                                aria-expanded={openSnap}
                                onClick={() => setExpandedSnap(openSnap ? null : snap.id)}
                              >
                                {snap.id}
                              </button>
                              <span className="bt-time">{formatBytes(snap.size_bytes)}</span>
                              <button
                                type="button"
                                className="bt-mini-btn"
                                onClick={() => handleRestoreInModal(snap.id)}
                              >
                                Restore
                              </button>
                            </div>
                            {openSnap && (
                              <pre className="bt-file-preview pv">
                                {snap.content || '(Empty snapshot)'}
                              </pre>
                            )}
                          </li>
                        )
                      })}
                    </ul>
                  )}
                </section>
              )}
            </div>
          )}

          {tab === 'connectors' && (
            <div className="bt-form-stack">
              <div className="bt-section-bar">
                <p className="bt-section-hint">
                  Enter OS keychain reference ids only (for example{' '}
                  <code>openremote/bots/github-app</code>). Raw API keys, bot tokens, private keys,
                  and JWTs are rejected before saving.
                </p>
                <button
                  ref={addConnBtnRef}
                  type="button"
                  className="bt-btn"
                  data-picker="bot-add-connector"
                  aria-haspopup="listbox"
                  aria-expanded={picker === 'add-conn'}
                  onClick={() => setPicker(picker === 'add-conn' ? null : 'add-conn')}
                >
                  <Plus size={13} weight="bold" aria-hidden="true" />
                  Add connector
                  <CaretDown size={11} aria-hidden="true" />
                </button>
              </div>

              {connectorList.length === 0 ? (
                <p className="bt-empty-panel">
                  No connectors configured yet. This bot stays local inside OpenRemote until you add
                  one.
                </p>
              ) : (
                connectorList.map((conn, index) => {
                  const spec = connectorSpec(conn.kind)
                  if (!spec) return null
                  const patchConn = (patch) => {
                    const next = connectorList.slice()
                    next[index] = { ...conn, ...patch }
                    updateConnectors(next)
                  }
                  const removeConn = () => {
                    updateConnectors(connectorList.filter((_, i) => i !== index))
                  }
                  const cardErr = validateConnector(cleanConnector(conn))

                  return (
                    <section key={`${conn.kind}-${index}`} className="bt-subcard">
                      <header className="bt-subcard-head">
                        <div>
                          <strong>{spec.label}</strong>
                          <span className="bt-subcard-note">{spec.summary}</span>
                        </div>
                        <div className="bt-subcard-actions">
                          <Toggle
                            checked={conn.enabled !== false}
                            onChange={() => patchConn({ enabled: conn.enabled === false })}
                            label={`Enable ${spec.label} connector`}
                          />
                          <button
                            type="button"
                            className="bt-icon-btn bt-icon-btn--danger"
                            onClick={removeConn}
                            aria-label={`Remove ${spec.label} connector`}
                            title="Remove connector"
                          >
                            <TrashSimple size={14} />
                          </button>
                        </div>
                      </header>

                      <div className="bt-form-grid">
                        {conn.kind === 'webhook' && (
                          <label className="bt-field">
                            <span>Webhook id (slug)</span>
                            <input
                              type="text"
                              className="bt-mono-input"
                              value={conn.id ?? ''}
                              onChange={(e) => patchConn({ id: e.target.value.toLowerCase() })}
                              placeholder="ci-alerts"
                            />
                          </label>
                        )}
                        {spec.refFields.map((ref) => {
                          const raw = conn[ref.key] ?? ''
                          const fieldErr =
                            raw.trim().length > 0 || ref.required
                              ? validateKeychainRef(`${spec.kind}.${ref.key}`, raw)
                              : null
                          return (
                            <label key={ref.key} className="bt-field">
                              <span>{ref.label}</span>
                              <input
                                type="text"
                                className={`bt-mono-input${raw.trim() && fieldErr ? ' is-invalid' : ''}`}
                                value={raw}
                                onChange={(e) => patchConn({ [ref.key]: e.target.value })}
                                placeholder={ref.placeholder}
                                spellCheck={false}
                              />
                              {raw.trim() && fieldErr && (
                                <span className="bt-field-err">{fieldErr}</span>
                              )}
                            </label>
                          )
                        })}
                        {conn.kind === 'telegram' && (
                          <label className="bt-field">
                            <span>Allowed chat ids (comma separated)</span>
                            <input
                              type="text"
                              className="bt-mono-input"
                              value={joinList(conn.allowed_chat_ids)}
                              onChange={(e) =>
                                patchConn({ allowed_chat_ids: parseTokenList(e.target.value) })
                              }
                              placeholder="-1001234567890"
                            />
                          </label>
                        )}
                        {conn.kind === 'slack' && (
                          <label className="bt-field">
                            <span>Channels (comma separated)</span>
                            <input
                              type="text"
                              className="bt-mono-input"
                              value={joinList(conn.channels)}
                              onChange={(e) => patchConn({ channels: parseTokenList(e.target.value) })}
                              placeholder="C01234567, #eng-triage"
                            />
                          </label>
                        )}
                        {conn.kind === 'discord' && (
                          <label className="bt-field">
                            <span>Channel ids (comma separated)</span>
                            <input
                              type="text"
                              className="bt-mono-input"
                              value={joinList(conn.channel_ids)}
                              onChange={(e) =>
                                patchConn({ channel_ids: parseTokenList(e.target.value) })
                              }
                              placeholder="123456789012345678"
                            />
                          </label>
                        )}
                        {conn.kind === 'github' && (
                          <>
                            <label className="bt-field">
                              <span>Repositories (owner/name)</span>
                              <input
                                type="text"
                                className="bt-mono-input"
                                value={joinList(conn.repositories)}
                                onChange={(e) =>
                                  patchConn({ repositories: parseTokenList(e.target.value) })
                                }
                                placeholder="org/repo-a, org/repo-b"
                              />
                            </label>
                            <label className="bt-field">
                              <span>Events (comma separated)</span>
                              <input
                                type="text"
                                className="bt-mono-input"
                                value={joinList(conn.events)}
                                onChange={(e) => patchConn({ events: parseTokenList(e.target.value) })}
                                placeholder="pull_request, issue_comment"
                              />
                            </label>
                          </>
                        )}
                        {conn.kind === 'linear' && (
                          <>
                            <label className="bt-field">
                              <span>Team keys</span>
                              <input
                                type="text"
                                className="bt-mono-input"
                                value={joinList(conn.team_keys)}
                                onChange={(e) =>
                                  patchConn({ team_keys: parseTokenList(e.target.value) })
                                }
                                placeholder="ENG, OPS"
                              />
                            </label>
                            <label className="bt-field">
                              <span>Trigger label (optional)</span>
                              <input
                                type="text"
                                value={conn.trigger_label ?? ''}
                                onChange={(e) => patchConn({ trigger_label: e.target.value })}
                                placeholder="triage-bot"
                              />
                            </label>
                          </>
                        )}
                        {conn.kind === 'webhook' && (
                          <label className="bt-field">
                            <span>Event filters (supports trailing *)</span>
                            <input
                              type="text"
                              className="bt-mono-input"
                              value={joinList(conn.event_filters)}
                              onChange={(e) =>
                                patchConn({ event_filters: parseTokenList(e.target.value) })
                              }
                              placeholder="deploy.*, check_run.completed"
                            />
                          </label>
                        )}
                      </div>

                      {conn.kind === 'google' && (
                        <div className="bt-toggle-row">
                          <label>
                            <Toggle
                              checked={Boolean(conn.gmail_enabled)}
                              onChange={() => patchConn({ gmail_enabled: !conn.gmail_enabled })}
                              label="Enable Gmail"
                            />
                            Gmail
                          </label>
                          <label>
                            <Toggle
                              checked={Boolean(conn.calendar_enabled)}
                              onChange={() =>
                                patchConn({ calendar_enabled: !conn.calendar_enabled })
                              }
                              label="Enable Calendar"
                            />
                            Calendar
                          </label>
                          <label>
                            <Toggle
                              checked={Boolean(conn.drive_enabled)}
                              onChange={() => patchConn({ drive_enabled: !conn.drive_enabled })}
                              label="Enable Drive"
                            />
                            Drive
                          </label>
                        </div>
                      )}

                      {cardErr && !spec.refFields.some((r) => (conn[r.key] ?? '').trim().length > 0 && validateKeychainRef(`${spec.kind}.${r.key}`, conn[r.key])) && (
                        <span className="bt-field-err">{cardErr}</span>
                      )}
                    </section>
                  )
                })
              )}
            </div>
          )}

          {tab === 'acl' && (
            <div className="bt-form-stack">
              <p className="bt-section-hint">
                Access fails closed: anyone not explicitly listed is refused before a turn can
                start. Explicit deny rules always override allow rules and owner identities.
              </p>

              <label className="bt-field">
                <span>Owner label shown in refusal message</span>
                <input
                  type="text"
                  value={draft.acl?.owner ?? ''}
                  onChange={(e) => updateAcl({ ...draft.acl, owner: e.target.value })}
                  placeholder="Your name (optional)"
                />
                <span className="bt-field-note">
                  Refusal preview: &quot;{aclOwnerHint(draft.acl)}&quot;
                </span>
              </label>

              <section className="bt-subcard">
                <header className="bt-subcard-head">
                  <strong>Owner identities</strong>
                  <span className="bt-subcard-note">
                    Bound per connector so a username on one platform cannot impersonate another.
                  </span>
                </header>
                <div className="bt-inline-add">
                  <button
                    ref={ownerConnBtnRef}
                    type="button"
                    className="bt-btn"
                    data-picker="bot-owner-conn"
                    aria-haspopup="listbox"
                    aria-expanded={picker === 'owner-conn'}
                    onClick={() => setPicker(picker === 'owner-conn' ? null : 'owner-conn')}
                  >
                    {connectorLabel(ownerConn)}
                    <CaretDown size={11} aria-hidden="true" />
                  </button>
                  <input
                    type="text"
                    className="bt-mono-input"
                    value={ownerReqId}
                    onChange={(e) => setOwnerReqId(e.target.value)}
                    placeholder="@handle or external user id"
                    aria-label="Owner external identity"
                  />
                  <button
                    type="button"
                    className="bt-btn"
                    disabled={!ownerReqId.trim()}
                    onClick={() => {
                      updateAcl(addOwnerIdentity(draft.acl, ownerConn, ownerReqId))
                      setOwnerReqId('')
                    }}
                  >
                    Add
                  </button>
                </div>
                {(draft.acl?.owner_identities ?? []).length > 0 && (
                  <div className="bt-chip-list">
                    {draft.acl.owner_identities.map((entry) => (
                      <span
                        key={`${entry.connector}:${entry.requester_id}`}
                        className="bt-chip bt-chip--removable"
                      >
                        {connectorLabel(entry.connector)}: {entry.requester_id}
                        <button
                          type="button"
                          aria-label={`Remove owner ${entry.requester_id} on ${connectorLabel(entry.connector)}`}
                          onClick={() =>
                            updateAcl(
                              removeOwnerIdentity(draft.acl, entry.connector, entry.requester_id),
                            )
                          }
                        >
                          <X size={10} weight="bold" />
                        </button>
                      </span>
                    ))}
                  </div>
                )}
              </section>

              <div className="bt-section-bar">
                <span className="bt-field-label">Connector allowlists</span>
                {addableAclSpecs.length > 0 && (
                  <button
                    ref={addAclBtnRef}
                    type="button"
                    className="bt-btn"
                    data-picker="bot-add-acl"
                    aria-haspopup="listbox"
                    aria-expanded={picker === 'add-acl'}
                    onClick={() => setPicker(picker === 'add-acl' ? null : 'add-acl')}
                  >
                    <Plus size={13} weight="bold" aria-hidden="true" />
                    Add rule
                    <CaretDown size={11} aria-hidden="true" />
                  </button>
                )}
              </div>

              {aclRules.length === 0 ? (
                <p className="bt-empty-panel">
                  No connector rules yet. Only listed owner identities may trigger turns.
                </p>
              ) : (
                aclRules.map((rule) => {
                  const patchRule = (patch) =>
                    updateAcl(upsertConnectorAcl(draft.acl, { ...rule, ...patch }))
                  return (
                    <section key={rule.connector} className="bt-subcard">
                      <header className="bt-subcard-head">
                        <strong>{connectorLabel(rule.connector)}</strong>
                        <div className="bt-subcard-actions">
                          <label className="bt-inline-toggle">
                            <Toggle
                              checked={Boolean(rule.allow_all_authenticated)}
                              onChange={() =>
                                patchRule({ allow_all_authenticated: !rule.allow_all_authenticated })
                              }
                              label={`Allow all authenticated requesters on ${connectorLabel(rule.connector)}`}
                            />
                            <span>Allow all authenticated</span>
                          </label>
                          <button
                            type="button"
                            className="bt-icon-btn bt-icon-btn--danger"
                            onClick={() => updateAcl(removeConnectorAcl(draft.acl, rule.connector))}
                            aria-label={`Remove ${connectorLabel(rule.connector)} ACL rule`}
                          >
                            <TrashSimple size={14} />
                          </button>
                        </div>
                      </header>
                      <div className="bt-form-grid">
                        <label className="bt-field">
                          <span>Allowed requesters</span>
                          <input
                            type="text"
                            className="bt-mono-input"
                            value={joinList(rule.allowed_requesters)}
                            onChange={(e) =>
                              patchRule({ allowed_requesters: parseTokenList(e.target.value) })
                            }
                            placeholder="@alice, @bob"
                          />
                        </label>
                        <label className="bt-field">
                          <span>Denied requesters (always wins)</span>
                          <input
                            type="text"
                            className="bt-mono-input"
                            value={joinList(rule.denied_requesters)}
                            onChange={(e) =>
                              patchRule({ denied_requesters: parseTokenList(e.target.value) })
                            }
                            placeholder="@spam-bot"
                          />
                        </label>
                        <label className="bt-field">
                          <span>Allowed channels / repos (empty = all)</span>
                          <input
                            type="text"
                            className="bt-mono-input"
                            value={joinList(rule.allowed_channels)}
                            onChange={(e) =>
                              patchRule({ allowed_channels: parseTokenList(e.target.value) })
                            }
                            placeholder="org/repo, #eng"
                          />
                        </label>
                        <label className="bt-field">
                          <span>Allowed events (supports trailing *)</span>
                          <input
                            type="text"
                            className="bt-mono-input"
                            value={joinList(rule.allowed_events)}
                            onChange={(e) =>
                              patchRule({ allowed_events: parseTokenList(e.target.value) })
                            }
                            placeholder="pull_request.*, issues.opened"
                          />
                        </label>
                      </div>
                    </section>
                  )
                })
              )}

              <section className="bt-subcard">
                <header className="bt-subcard-head">
                  <strong>Test access rule</strong>
                  <span
                    className={`bt-guard-badge bt-guard-badge--${
                      testResult?.decision === 'allowed' ? 'ok' : 'danger'
                    }`}
                  >
                    {testResult?.decision === 'allowed'
                      ? 'Allowed'
                      : `Denied (${testResult?.reason ?? 'blocked'})`}
                  </span>
                </header>
                <div className="bt-form-grid">
                  <div className="bt-field">
                    <span>Connector</span>
                    <button
                      ref={testConnBtnRef}
                      type="button"
                      className="dv-select"
                      data-picker="bot-test-conn"
                      aria-haspopup="listbox"
                      aria-expanded={picker === 'test-conn'}
                      onClick={() => setPicker(picker === 'test-conn' ? null : 'test-conn')}
                    >
                      <span>{connectorLabel(testReq.connector)}</span>
                      <CaretDown size={11} aria-hidden="true" />
                    </button>
                  </div>
                  <label className="bt-field">
                    <span>Requester</span>
                    <input
                      type="text"
                      className="bt-mono-input"
                      value={testReq.requester_id}
                      onChange={(e) => setTestReq({ ...testReq, requester_id: e.target.value })}
                      placeholder="@teammate"
                    />
                  </label>
                  <label className="bt-field">
                    <span>Channel / repo (optional)</span>
                    <input
                      type="text"
                      className="bt-mono-input"
                      value={testReq.channel_id}
                      onChange={(e) => setTestReq({ ...testReq, channel_id: e.target.value })}
                      placeholder="org/repo"
                    />
                  </label>
                  <label className="bt-field">
                    <span>Event (optional)</span>
                    <input
                      type="text"
                      className="bt-mono-input"
                      value={testReq.event}
                      onChange={(e) => setTestReq({ ...testReq, event: e.target.value })}
                      placeholder="pull_request.opened"
                    />
                  </label>
                </div>
              </section>
            </div>
          )}

          {tab === 'import' && (
            <div className="bt-form-stack">
              <p className="bt-section-hint">
                Secret-stripping importer for Orca, PandaCode, OpenClaw, and plain Markdown bot
                folders. Refuses symlinks, skips <code>.env*</code>, <code>*.key</code>,{' '}
                <code>*.pem</code>, <code>*secret*</code>, <code>*token*</code>,{' '}
                <code>connectors.json</code>, forces <strong>Ask for approval</strong>, and pauses
                every imported automation.
              </p>

              <div className="bt-import-pickers">
                <input
                  ref={folderInputRef}
                  type="file"
                  multiple
                  webkitdirectory=""
                  hidden
                  onChange={(e) => {
                    handleFilesSelected(e.target.files)
                    e.target.value = ''
                  }}
                />
                <input
                  ref={filesInputRef}
                  type="file"
                  multiple
                  hidden
                  onChange={(e) => {
                    handleFilesSelected(e.target.files)
                    e.target.value = ''
                  }}
                />
                <button
                  type="button"
                  className="bt-btn bt-btn--primary"
                  onClick={() => folderInputRef.current?.click()}
                >
                  <FolderOpen size={14} aria-hidden="true" />
                  Choose bot folder
                </button>
                <button
                  type="button"
                  className="bt-btn"
                  onClick={() => filesInputRef.current?.click()}
                >
                  <UploadSimple size={14} aria-hidden="true" />
                  Pick individual files
                </button>
              </div>

              <details className="bt-paste-box">
                <summary>Or paste SOUL.md / manifest JSON to preview stripping</summary>
                <div className="bt-form-stack">
                  <label className="bt-field">
                    <span>SOUL.md</span>
                    <textarea
                      className="bt-md-editor"
                      rows={4}
                      value={importPasteSoul}
                      onChange={(e) => setImportPasteSoul(e.target.value)}
                      placeholder="# Imported Bot..."
                      spellCheck={false}
                    />
                  </label>
                  <label className="bt-field">
                    <span>Manifest JSON (optional)</span>
                    <textarea
                      className="bt-md-editor"
                      rows={4}
                      value={importPasteManifest}
                      onChange={(e) => setImportPasteManifest(e.target.value)}
                      placeholder='{"name": "My Bot", "automations": []}'
                      spellCheck={false}
                    />
                  </label>
                  <div>
                    <button
                      type="button"
                      className="bt-btn"
                      disabled={!importPasteSoul.trim() && !importPasteManifest.trim()}
                      onClick={handlePreviewPaste}
                    >
                      Run secret-stripping scan
                    </button>
                  </div>
                </div>
              </details>

              {importPreview && !importPreview.ok && (
                <p className="bt-modal-error" role="alert">
                  {importPreview.error}
                </p>
              )}

              {importPreview?.ok && (
                <section className="bt-subcard bt-import-report" aria-label="Import scan report">
                  <header className="bt-subcard-head">
                    <div>
                      <strong>{importPreview.bundle.config.name}</strong>
                      <span className="bt-handle">@{importPreview.bundle.config.handle}</span>
                    </div>
                    <div className="bt-chip-list">
                      <span className="bt-chip">
                        {IMPORT_LAYOUT_LABELS[importPreview.detected_layout] ??
                          importPreview.detected_layout}
                      </span>
                      <span className="bt-guard-badge bt-guard-badge--ok">
                        <ShieldCheck size={11} aria-hidden="true" />
                        Ask for approval
                      </span>
                    </div>
                  </header>

                  <div className="bt-chip-list">
                    {importPreview.imported_soul_from && (
                      <span className="bt-chip bt-chip--mono">
                        SOUL: {importPreview.imported_soul_from}
                      </span>
                    )}
                    {importPreview.imported_memory_from && (
                      <span className="bt-chip bt-chip--mono">
                        MEMORY: {importPreview.imported_memory_from}
                      </span>
                    )}
                    {importPreview.manifest_path && (
                      <span className="bt-chip bt-chip--mono">
                        Manifest: {importPreview.manifest_path}
                      </span>
                    )}
                    <span className="bt-chip">
                      {importPreview.automations.length} paused{' '}
                      {importPreview.automations.length === 1 ? 'automation' : 'automations'}
                    </span>
                    <span className="bt-chip">
                      {importPreview.skipped.length} skipped / stripped
                    </span>
                  </div>

                  {importPreview.warnings.length > 0 && (
                    <ul className="bt-warn-list">
                      {importPreview.warnings.map((note, idx) => (
                        <li key={idx}>{note}</li>
                      ))}
                    </ul>
                  )}

                  {importPreview.automations.length > 0 && (
                    <div className="bt-import-sub">
                      <strong>Automations (all forced paused)</strong>
                      <ul>
                        {importPreview.automations.map((auto) => (
                          <li key={auto.id}>
                            <span>{auto.name}</span>
                            <code>{auto.schedule_or_event || auto.trigger_type}</code>
                            <span className="bt-chip">Paused</span>
                          </li>
                        ))}
                      </ul>
                    </div>
                  )}

                  {importPreview.skipped.length > 0 && (
                    <div className="bt-import-sub">
                      <strong>Skipped files &amp; stripped fields</strong>
                      <ul>
                        {importPreview.skipped.map((item, idx) => (
                          <li key={`${item.relative_path}-${idx}`}>
                            <code>{item.relative_path}</code>
                            <span className="bt-chip">{item.reason}</span>
                            <span className="bt-skip-detail">{item.detail}</span>
                          </li>
                        ))}
                      </ul>
                    </div>
                  )}

                  <div className="bt-import-apply">
                    <button
                      type="button"
                      className="bt-btn bt-btn--primary"
                      disabled={saving}
                      onClick={applyImportAsNew}
                    >
                      {onImportComplete ? 'Import safe bot' : 'Load into draft'}
                    </button>
                  </div>
                </section>
              )}
            </div>
          )}
        </div>

        <footer className="bt-modal-foot">
          <span className="bt-modal-foot-note">
            No raw secrets leave your OS keychain.
          </span>
          <div className="bt-modal-foot-actions">
            <button type="button" className="bt-btn" onClick={onClose}>
              Cancel
            </button>
            {tab !== 'import' && (
              <button
                type="button"
                className="bt-btn bt-btn--primary"
                disabled={saving}
                onClick={handleSave}
              >
                {saving ? 'Saving...' : isNew ? 'Create bot' : 'Save changes'}
              </button>
            )}
          </div>
        </footer>

        {picker === 'app' && (
          <PickerMenu
            label="Choose App"
            searchPlaceholder="Filter Apps..."
            items={appChoices}
            selectedId={draft.config.harness_id}
            anchor={anchorFor(appBtnRef)}
            opener={appBtnRef.current}
            renderIcon={(item) => <HarnessMark harness={item.id} size={14} />}
            onChoose={(item) => {
              updateConfig({ harness_id: item.id })
              setPicker(null)
            }}
            onClose={() => setPicker(null)}
          />
        )}

        {picker === 'perm' && (
          <PickerMenu
            label="Choose approval policy"
            hideSearch
            wide
            items={PERMISSION_MODES.map((m) => ({ id: m.id, name: m.label, detail: m.note }))}
            selectedId={draft.config.permission_mode}
            anchor={anchorFor(permBtnRef)}
            opener={permBtnRef.current}
            onChoose={(item) => {
              updateConfig({ permission_mode: item.id })
              setPicker(null)
            }}
            onClose={() => setPicker(null)}
          />
        )}

        {picker === 'add-conn' && (
          <PickerMenu
            label="Add connector"
            searchPlaceholder="Filter platforms..."
            wide
            items={CONNECTOR_SPECS.map((s) => ({ id: s.kind, name: s.label, detail: s.summary }))}
            anchor={anchorFor(addConnBtnRef)}
            opener={addConnBtnRef.current}
            onChoose={(item) => {
              const spec = connectorSpec(item.id)
              if (spec) {
                const entry = spec.defaults()
                if (spec.kind === 'webhook') {
                  const used = new Set(connectorList.filter((c) => c.kind === 'webhook').map((c) => c.id))
                  let suffix = 1
                  while (used.has(entry.id)) {
                    suffix += 1
                    entry.id = `custom-hook-${suffix}`
                  }
                }
                updateConnectors([...connectorList, entry])
              }
              setPicker(null)
            }}
            onClose={() => setPicker(null)}
          />
        )}

        {picker === 'owner-conn' && (
          <PickerMenu
            label="Owner connector"
            hideSearch
            items={CONNECTOR_SPECS.map((s) => ({ id: s.kind, name: s.label }))}
            selectedId={ownerConn}
            anchor={anchorFor(ownerConnBtnRef)}
            opener={ownerConnBtnRef.current}
            onChoose={(item) => {
              setOwnerConn(item.id)
              setPicker(null)
            }}
            onClose={() => setPicker(null)}
          />
        )}

        {picker === 'add-acl' && (
          <PickerMenu
            label="Add connector allowlist"
            hideSearch
            items={addableAclSpecs.map((s) => ({ id: s.kind, name: s.label }))}
            anchor={anchorFor(addAclBtnRef)}
            opener={addAclBtnRef.current}
            onChoose={(item) => {
              updateAcl(upsertConnectorAcl(draft.acl, createConnectorAcl(item.id)))
              setPicker(null)
            }}
            onClose={() => setPicker(null)}
          />
        )}

        {picker === 'test-conn' && (
          <PickerMenu
            label="Test connector"
            hideSearch
            items={CONNECTOR_SPECS.map((s) => ({ id: s.kind, name: s.label }))}
            selectedId={testReq.connector}
            anchor={anchorFor(testConnBtnRef)}
            opener={testConnBtnRef.current}
            onChoose={(item) => {
              setTestReq({ ...testReq, connector: item.id })
              setPicker(null)
            }}
            onClose={() => setPicker(null)}
          />
        )}
      </div>
    </div>
  )
}

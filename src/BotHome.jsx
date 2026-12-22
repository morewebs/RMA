// Bot detail surface: compact header, quiet Safety Guard disclosure, focused
// activity sections (Needs You, In Progress / Waiting, Automations &
// Suggestions), and on-demand SOUL.md / MEMORY.md previews.

import { useEffect, useMemo, useRef, useState } from 'react'
import {
  ArrowCounterClockwise,
  ArrowLeft,
  Brain,
  CaretDown,
  CaretRight,
  Check,
  Copy,
  DownloadSimple,
  Eye,
  EyeSlash,
  FileText,
  Flask,
  Globe,
  PaperPlaneTilt,
  Pause,
  PencilSimple,
  Play,
  Plugs,
  Plus,
  PushPin,
  PushPinSlash,
  ShieldCheck,
  TrashSimple,
  Warning,
  X,
} from '@phosphor-icons/react'
import BotFace from './BotFace.jsx'
import PickerMenu from './PickerMenu.jsx'
import Toggle from './Toggle.jsx'
import { HarnessMark } from './brand-marks.jsx'
import {
  BOUNDARY_ACTIONS,
  GUARD_ACTIONS,
  GUARD_PRECEDENCE,
  GUARD_RULE_KINDS,
  backendDisplayLabel,
  connectorLabel,
  listMemorySnapshots,
  memoryModeLabel,
  openBotQuestions,
  partitionBotThreads,
  permissionModeLabel,
  requiresExternalExposureWarning,
  slugifyBotId,
} from './bots.js'
import { errorCopy } from './error-copy.js'
import { harnessLabel } from './harness-names.js'
import { relativeTime } from './relative-time.js'
import { armRow, clearRow, rowIsArmed } from './row-confirm.js'

const DEFAULT_QUICK_REPLIES = ['Approve', 'Ask for details', 'Hold']

const GUARD_TABS = [
  { id: 'rules', label: 'Precedence & Rules' },
  { id: 'boundaries', label: 'Boundaries' },
  { id: 'whatif', label: 'What-If' },
]

function verdictTone(verdict) {
  if (verdict === 'allow') return 'ok'
  if (verdict === 'deny') return 'danger'
  return 'accent'
}

function verdictLabel(verdict) {
  if (verdict === 'allow') return 'Allow'
  if (verdict === 'deny') return 'Deny'
  if (verdict === 'handoff') return 'Human handoff'
  return 'Ask'
}

function downloadCsvFile(filename, csvText) {
  if (typeof document === 'undefined') return false
  const url = `data:text/csv;charset=utf-8,${encodeURIComponent(String(csvText ?? ''))}`
  const link = document.createElement('a')
  link.href = url
  link.download = filename
  document.body.appendChild(link)
  link.click()
  link.remove()
  return true
}

function formatStamp(ms) {
  if (!ms || !Number.isFinite(ms) || ms <= 0) return null
  return relativeTime(ms)
}

function previewSnippet(text, maxLines = 8) {
  const clean = String(text ?? '').trim()
  if (!clean) return '(Empty)'
  return clean.split('\n').slice(0, maxLines).join('\n')
}

export default function BotHome({
  bot,
  pinned = false,
  allBots = [],
  harnesses = [],
  onBack = null,
  onTogglePin,
  onTogglePause,
  onToggleHide = null,
  onDuplicate = null,
  onEdit,
  onDelete,
  onResetMemory = null,
  onReplyThread,
  onCloseThread,
  onRespondQuestion = null,
  onDismissQuestion = null,
  onToggleAutomation,
  onPromoteSuggestion,
  onDismissSuggestion,
  onUndoMemory,
  onSaveGuardRules = null,
  onListBoundaries = null,
  onSaveBoundaries = null,
  onTranslateBoundary = null,
  onCheckWhatIf = null,
  onExportAuditCsv = null,
  onStartChat = null,
}) {
  const whatIfActionBtnRef = useRef(null)

  const [replyDrafts, setReplyDrafts] = useState({})
  const [questionDrafts, setQuestionDrafts] = useState({})
  const [armedDelete, setArmedDelete] = useState(null)
  const [armedReset, setArmedReset] = useState(null)
  const [guardOpen, setGuardOpen] = useState(false)
  const [guardTab, setGuardTab] = useState('rules')
  const [openDoc, setOpenDoc] = useState(null)

  // Guard rules form state.
  const [newRuleKind, setNewRuleKind] = useState('deny')
  const [newRuleTool, setNewRuleTool] = useState('')
  const [newRulePattern, setNewRulePattern] = useState('')
  const [guardStatus, setGuardStatus] = useState(null)

  // Boundaries state.
  const [boundaries, setBoundaries] = useState([])
  const [boundariesLoaded, setBoundariesLoaded] = useState(false)
  const [boundaryInput, setBoundaryInput] = useState('')
  const [translatedBoundary, setTranslatedBoundary] = useState(null)
  const [boundaryBusy, setBoundaryBusy] = useState(false)

  // What-If simulator state.
  const [whatIfActionPicker, setWhatIfActionPicker] = useState(false)
  const [whatIfForm, setWhatIfForm] = useState({
    action: 'run_command',
    tool_name: 'bash',
    command_or_target: '',
    host: '',
    unattended: false,
  })
  const [whatIfResult, setWhatIfResult] = useState(null)
  const [whatIfBusy, setWhatIfBusy] = useState(false)

  // Audit CSV status.
  const [auditBusy, setAuditBusy] = useState(false)

  const config = bot.config
  const { needsYou, active, closed } = useMemo(() => partitionBotThreads(bot.threads), [bot.threads])
  const openQuestions = useMemo(() => openBotQuestions(bot), [bot])
  const snapshots = useMemo(() => listMemorySnapshots(bot.memory_history), [bot.memory_history])
  const enabledConnectors = useMemo(
    () => (bot.connectors?.connectors ?? []).filter((entry) => entry.enabled),
    [bot.connectors],
  )
  const delegationHandles = useMemo(() => {
    const ids = Array.isArray(config.delegation_bot_ids) ? config.delegation_bot_ids : []
    const byId = new Map((Array.isArray(allBots) ? allBots : []).map((b) => [b.config?.id, b]))
    return ids.map((id) => {
      const target = byId.get(id)
      return target?.config?.handle ? `@${target.config.handle}` : `@${id}`
    })
  }, [config.delegation_bot_ids, allBots])

  useEffect(() => {
    setGuardStatus(null)
    setWhatIfResult(null)
    setTranslatedBoundary(null)
    setArmedDelete(null)
    setArmedReset(null)
  }, [config.id])

  useEffect(() => {
    if (!guardOpen || guardTab !== 'boundaries' || boundariesLoaded || !onListBoundaries) return
    let cancelled = false
    onListBoundaries()
      .then((res) => {
        if (!cancelled) {
          setBoundaries(Array.isArray(res?.boundaries) ? res.boundaries : [])
          setBoundariesLoaded(true)
        }
      })
      .catch((err) => {
        if (!cancelled) setGuardStatus({ ok: false, text: errorCopy(err) })
      })
    return () => {
      cancelled = true
    }
  }, [guardOpen, guardTab, boundariesLoaded, onListBoundaries])

  const showExposureWarning =
    requiresExternalExposureWarning(config.permission_mode) && enabledConnectors.length > 0
  const isActive = config.enabled && !config.paused
  const isHidden = Boolean(bot.preferences?.hidden)
  const isRemote =
    config.backend?.kind === 'remote_ag_ui' || config.backend?.kind === 'remote_mastra'
  const appName = harnessLabel(config.harness_id, harnesses) || config.harness_id
  const runtimeLabel = backendDisplayLabel(config, appName)
  const armed = rowIsArmed(armedDelete, config.id)
  const resetArmed = rowIsArmed(armedReset, config.id)
  const automations = bot.automations ?? []
  const suggestions = bot.suggestions ?? []
  const guardRules = bot.guard_rules ?? []
  const totalNeedsYou = needsYou.length + openQuestions.length

  const submitReply = (threadId, text) => {
    const clean = String(text ?? '').trim()
    if (!clean) return
    onReplyThread(config.id, threadId, clean)
    const next = { ...replyDrafts }
    delete next[threadId]
    setReplyDrafts(next)
  }

  const submitQuestionReply = (qid, text) => {
    const clean = String(text ?? '').trim()
    if (!clean || !onRespondQuestion) return
    onRespondQuestion(config.id, qid, clean)
    const next = { ...questionDrafts }
    delete next[qid]
    setQuestionDrafts(next)
  }

  const handleAddGuardRule = async (e) => {
    e.preventDefault()
    if (!onSaveGuardRules) return
    const pattern = newRulePattern.trim()
    if (!pattern) return
    const baseId = slugifyBotId(`${newRuleKind}-${pattern}`)
    const taken = new Set(guardRules.map((r) => r.id))
    let ruleId = baseId
    let n = 2
    while (taken.has(ruleId)) {
      ruleId = `${baseId}-${n}`
      n += 1
    }
    const nextRule = {
      id: ruleId,
      kind: newRuleKind,
      pattern,
      match_mode: 'auto',
      ...(newRuleTool.trim() ? { tool: newRuleTool.trim() } : {}),
    }
    setGuardStatus(null)
    try {
      await onSaveGuardRules(config.id, [...guardRules, nextRule])
      setNewRuleTool('')
      setNewRulePattern('')
      setGuardStatus({ ok: true, text: `Saved ${newRuleKind} rule '${ruleId}'.` })
    } catch (err) {
      setGuardStatus({ ok: false, text: errorCopy(err) })
    }
  }

  const handleRemoveGuardRule = async (ruleId) => {
    if (!onSaveGuardRules) return
    setGuardStatus(null)
    try {
      await onSaveGuardRules(
        config.id,
        guardRules.filter((r) => r.id !== ruleId),
      )
      setGuardStatus({ ok: true, text: `Removed rule '${ruleId}'.` })
    } catch (err) {
      setGuardStatus({ ok: false, text: errorCopy(err) })
    }
  }

  const handleTranslateBoundary = async (e) => {
    e.preventDefault()
    if (!onTranslateBoundary || !boundaryInput.trim()) return
    setBoundaryBusy(true)
    setGuardStatus(null)
    try {
      const res = await onTranslateBoundary(boundaryInput.trim())
      const rule = res?.rule ?? null
      if (rule) {
        setTranslatedBoundary({ ...rule, bot_id: rule.bot_id ?? config.id })
      }
    } catch (err) {
      setGuardStatus({ ok: false, text: errorCopy(err) })
    } finally {
      setBoundaryBusy(false)
    }
  }

  const handleSaveTranslatedBoundary = async () => {
    if (!onSaveBoundaries || !translatedBoundary) return
    setBoundaryBusy(true)
    setGuardStatus(null)
    try {
      const nextList = [...boundaries, translatedBoundary]
      const res = await onSaveBoundaries(nextList)
      setBoundaries(Array.isArray(res?.boundaries) ? res.boundaries : nextList)
      setTranslatedBoundary(null)
      setBoundaryInput('')
      setGuardStatus({ ok: true, text: 'Boundary saved.' })
    } catch (err) {
      setGuardStatus({ ok: false, text: errorCopy(err) })
    } finally {
      setBoundaryBusy(false)
    }
  }

  const handleRemoveBoundary = async (boundaryId) => {
    if (!onSaveBoundaries) return
    setBoundaryBusy(true)
    setGuardStatus(null)
    try {
      const nextList = boundaries.filter((b) => b.id !== boundaryId)
      const res = await onSaveBoundaries(nextList)
      setBoundaries(Array.isArray(res?.boundaries) ? res.boundaries : nextList)
      setGuardStatus({ ok: true, text: 'Boundary removed.' })
    } catch (err) {
      setGuardStatus({ ok: false, text: errorCopy(err) })
    } finally {
      setBoundaryBusy(false)
    }
  }

  const handleRunWhatIf = async (e) => {
    e.preventDefault()
    if (!onCheckWhatIf || !whatIfForm.tool_name.trim()) return
    setWhatIfBusy(true)
    setGuardStatus(null)
    try {
      const res = await onCheckWhatIf({
        session_id: 'what-if-preview',
        bot_id: config.id,
        actor_id: 'local',
        action: whatIfForm.action,
        tool_name: whatIfForm.tool_name.trim(),
        command_or_target: whatIfForm.command_or_target.trim(),
        host: whatIfForm.host.trim() || null,
        initiator_kind: whatIfForm.unattended ? 'routine' : 'person',
      })
      if (res?.error) {
        setWhatIfResult(null)
        setGuardStatus({ ok: false, text: res.error })
      } else {
        setWhatIfResult(res?.result ?? null)
      }
    } catch (err) {
      setGuardStatus({ ok: false, text: errorCopy(err) })
    } finally {
      setWhatIfBusy(false)
    }
  }

  const handleExportAudit = async () => {
    if (!onExportAuditCsv || auditBusy) return
    setAuditBusy(true)
    setGuardStatus(null)
    try {
      const res = await onExportAuditCsv({ bot_id: config.id })
      const csv = res?.csv ?? ''
      downloadCsvFile(`rma-audit-${config.id}.csv`, csv)
      const lines = csv.trim() ? csv.trim().split('\n').length : 0
      const rows = lines > 0 ? Math.max(0, lines - 1) : 0
      setGuardStatus({ ok: true, text: `Exported audit CSV (${rows} ${rows === 1 ? 'row' : 'rows'}).` })
    } catch (err) {
      setGuardStatus({ ok: false, text: errorCopy(err) })
    } finally {
      setAuditBusy(false)
    }
  }

  const anchorFor = (ref) => {
    const rect = ref.current?.getBoundingClientRect()
    return rect ? { left: rect.left, top: rect.bottom + 4 } : null
  }

  return (
    <div className="bt-home">
      {onBack && (
        <button type="button" className="bt-back-btn" onClick={onBack}>
          <ArrowLeft className="rtl-flip" size={14} aria-hidden="true" />
          All bots
        </button>
      )}

      <header className="bt-home-head">
        <div className="bt-home-ident">
          <BotFace botId={config.id} avatar={config.avatar} dim={!isActive} showMark className="bt-face--home" />
          <div className="bt-home-titles">
            <div className="bt-home-title-row">
              <h1 className="pv">{config.name}</h1>
              <span className="bt-handle">@{config.handle}</span>
              <span className={`bt-state-label${isActive ? ' is-active' : ''}`}>
                <span className="bt-dot" aria-hidden="true" />
                {!config.enabled ? 'Disabled' : config.paused ? 'Paused' : 'Active'}
              </span>
            </div>
            <div className="bt-home-meta">
              <span className="bt-meta-item">
                {isRemote ? (
                  <Globe size={13} aria-hidden="true" />
                ) : (
                  config.harness_id && <HarnessMark harness={config.harness_id} size={13} />
                )}
                <span>{runtimeLabel}</span>
              </span>
              <span className="bt-sep" aria-hidden="true">·</span>
              <span>{permissionModeLabel(config.permission_mode)}</span>
              {config.isolated_computer && (
                <>
                  <span className="bt-sep" aria-hidden="true">·</span>
                  <span>Isolated computer</span>
                </>
              )}
              {isHidden && (
                <>
                  <span className="bt-sep" aria-hidden="true">·</span>
                  <span>Hidden</span>
                </>
              )}
              {enabledConnectors.length > 0 && (
                <>
                  <span className="bt-sep" aria-hidden="true">·</span>
                  <span>{enabledConnectors.map((c) => connectorLabel(c.kind)).join(', ')}</span>
                </>
              )}
              <span className="bt-sep" aria-hidden="true">·</span>
              <button
                type="button"
                className="bt-guard-link"
                aria-expanded={guardOpen}
                onClick={() => setGuardOpen((open) => !open)}
              >
                <ShieldCheck size={12} aria-hidden="true" />
                Safety Guard{guardRules.length > 0 ? ` (${guardRules.length})` : ''}
              </button>
            </div>
            {delegationHandles.length > 0 && (
              <div className="bt-delegation-row">
                <span>Can ask: {delegationHandles.join(', ')}</span>
                <button
                  type="button"
                  className="bt-text-btn"
                  onClick={() => onEdit('soul')}
                >
                  Edit
                </button>
              </div>
            )}
          </div>
        </div>

        <div className="bt-home-actions">
          {onStartChat && (
            <button type="button" className="bt-btn bt-btn--primary" onClick={() => onStartChat(bot)}>
              Open chat
            </button>
          )}
          <button type="button" className="bt-btn" onClick={() => onEdit('soul')}>
            <PencilSimple size={13} aria-hidden="true" />
            Configure
          </button>
          <button
            type="button"
            className="bt-icon-btn"
            onClick={() => onTogglePause(config.id)}
            title={config.paused ? 'Resume bot' : 'Pause bot'}
            aria-label={config.paused ? `Resume ${config.name}` : `Pause ${config.name}`}
          >
            {config.paused ? <Play size={14} /> : <Pause size={14} />}
          </button>
          <button
            type="button"
            className="bt-icon-btn"
            onClick={() => onTogglePin(config.id)}
            title={pinned ? 'Unpin bot' : 'Pin bot'}
            aria-label={pinned ? `Unpin ${config.name}` : `Pin ${config.name}`}
            aria-pressed={pinned}
          >
            {pinned ? <PushPinSlash size={14} /> : <PushPin size={14} />}
          </button>
          {onDuplicate && (
            <button
              type="button"
              className="bt-icon-btn"
              onClick={() => onDuplicate(config.id)}
              title="Duplicate bot"
              aria-label={`Duplicate ${config.name}`}
            >
              <Copy size={14} />
            </button>
          )}
          {onToggleHide && (
            <button
              type="button"
              className="bt-icon-btn"
              onClick={() => onToggleHide(config.id)}
              title={isHidden ? 'Unhide bot' : 'Hide bot'}
              aria-label={isHidden ? `Unhide ${config.name}` : `Hide ${config.name}`}
              aria-pressed={isHidden}
            >
              {isHidden ? <Eye size={14} /> : <EyeSlash size={14} />}
            </button>
          )}
        </div>
      </header>

      {showExposureWarning && (
        <div className="bt-alert" role="alert">
          <Warning size={15} aria-hidden="true" />
          <span>
            Full access is active with {enabledConnectors.length}{' '}
            {enabledConnectors.length === 1 ? 'external connector' : 'external connectors'}. Review
            your Access allowlist or switch to Ask for approval.
          </span>
        </div>
      )}

      {guardOpen && (
        <section className="bt-guard-drawer" aria-label="Safety Guard, Boundaries, and What-If">
          <div className="bt-guard-drawer-head">
            <strong>Safety Guard, Boundaries &amp; What-If</strong>
            <div className="bt-guard-head-actions">
              {onExportAuditCsv && (
                <button
                  type="button"
                  className="bt-btn bt-btn--sm"
                  disabled={auditBusy}
                  onClick={handleExportAudit}
                >
                  <DownloadSimple size={12} aria-hidden="true" />
                  {auditBusy ? 'Exporting...' : 'Audit CSV'}
                </button>
              )}
              <button
                type="button"
                className="bt-icon-btn"
                aria-label="Close Safety Guard details"
                onClick={() => setGuardOpen(false)}
              >
                <X size={12} weight="bold" />
              </button>
            </div>
          </div>

          <div className="bt-seg bt-guard-tabs" role="group" aria-label="Safety Guard tools">
            {GUARD_TABS.map((item) => (
              <button
                key={item.id}
                type="button"
                aria-pressed={guardTab === item.id}
                className={`bt-seg-btn${guardTab === item.id ? ' is-selected' : ''}`}
                onClick={() => {
                  setWhatIfActionPicker(false)
                  setGuardTab(item.id)
                }}
              >
                {item.label}
              </button>
            ))}
          </div>

          {guardStatus && (
            <p
              className={`bt-status-line ${guardStatus.ok ? 'bt-status-ok' : 'bt-status-err'}`}
              role="status"
            >
              {guardStatus.text}
            </p>
          )}

          {guardTab === 'rules' && (
            <div className="bt-guard-panel">
              <ol className="bt-guard-list">
                {GUARD_PRECEDENCE.map((tier) => {
                  const meta = GUARD_ACTIONS[tier.action]
                  return (
                    <li key={tier.id}>
                      <span className={`bt-guard-badge bt-guard-badge--${meta.tone}`}>{meta.label}</span>
                      <strong>{tier.label}</strong>
                      <span>{tier.note}</span>
                    </li>
                  )
                })}
              </ol>

              <div className="bt-guard-subhead">
                <strong>Per-Bot Guard rules ({guardRules.length})</strong>
              </div>

              {guardRules.length === 0 ? (
                <p className="bt-quiet-line">No custom Guard rules for this bot yet.</p>
              ) : (
                <ul className="bt-guard-rules-list">
                  {guardRules.map((rule) => (
                    <li key={rule.id} className="bt-guard-rule-row">
                      <span
                        className={`bt-guard-badge bt-guard-badge--${
                          rule.kind === 'deny' ? 'danger' : 'ok'
                        }`}
                      >
                        {rule.kind === 'deny' ? 'Deny' : 'Allow'}
                      </span>
                      {rule.tool && <span className="bt-chip bt-mono">{rule.tool}</span>}
                      <code className="bt-guard-pattern">{rule.pattern}</code>
                      {onSaveGuardRules && (
                        <button
                          type="button"
                          className="bt-icon-btn bt-icon-btn--danger"
                          aria-label={`Remove Guard rule ${rule.id}`}
                          title="Remove rule"
                          onClick={() => handleRemoveGuardRule(rule.id)}
                        >
                          <TrashSimple size={13} />
                        </button>
                      )}
                    </li>
                  ))}
                </ul>
              )}

              {onSaveGuardRules && (
                <form className="bt-guard-add-form" onSubmit={handleAddGuardRule}>
                  <div className="bt-seg" role="radiogroup" aria-label="Rule kind">
                    {GUARD_RULE_KINDS.map((item) => (
                      <button
                        key={item.id}
                        type="button"
                        role="radio"
                        aria-checked={newRuleKind === item.id}
                        className={`bt-seg-btn${newRuleKind === item.id ? ' is-selected' : ''}`}
                        onClick={() => setNewRuleKind(item.id)}
                      >
                        {item.label}
                      </button>
                    ))}
                  </div>
                  <input
                    type="text"
                    className="bt-mono-input"
                    value={newRuleTool}
                    onChange={(e) => setNewRuleTool(e.target.value)}
                    placeholder="Tool (optional, e.g. bash)"
                    aria-label="Guard rule tool"
                    spellCheck={false}
                  />
                  <input
                    type="text"
                    className="bt-mono-input"
                    value={newRulePattern}
                    onChange={(e) => setNewRulePattern(e.target.value)}
                    placeholder="Pattern (e.g. git status or *.env)"
                    aria-label="Guard rule pattern"
                    spellCheck={false}
                  />
                  <button
                    type="submit"
                    className="bt-btn bt-btn--sm"
                    disabled={!newRulePattern.trim()}
                  >
                    <Plus size={12} aria-hidden="true" />
                    Add rule
                  </button>
                </form>
              )}
            </div>
          )}

          {guardTab === 'boundaries' && (
            <div className="bt-guard-panel">
              <p className="bt-section-hint">
                Write a boundary in plain English and translate it to a fail-closed Cedar rule (forbid always beats permit).
              </p>
              {onTranslateBoundary && (
                <form className="bt-reply-form" onSubmit={handleTranslateBoundary}>
                  <input
                    type="text"
                    value={boundaryInput}
                    onChange={(e) => setBoundaryInput(e.target.value)}
                    placeholder="e.g. Never run shell commands during unattended routines"
                    aria-label="Describe boundary in plain English"
                  />
                  <button
                    type="submit"
                    className="bt-btn bt-btn--sm"
                    disabled={!boundaryInput.trim() || boundaryBusy}
                  >
                    {boundaryBusy ? 'Translating...' : 'Translate'}
                  </button>
                </form>
              )}

              {translatedBoundary && (
                <div className="bt-subcard">
                  <div className="bt-subcard-head">
                    <strong>{translatedBoundary.name}</strong>
                    <span
                      className={`bt-guard-badge bt-guard-badge--${
                        translatedBoundary.effect === 'forbid' ? 'danger' : 'ok'
                      }`}
                    >
                      {translatedBoundary.effect}
                    </span>
                  </div>
                  {translatedBoundary.cedar_text && (
                    <pre className="bt-cedar-preview">{translatedBoundary.cedar_text}</pre>
                  )}
                  <div className="bt-form-foot">
                    <button
                      type="button"
                      className="bt-btn bt-btn--sm"
                      onClick={() => setTranslatedBoundary(null)}
                    >
                      Discard
                    </button>
                    {onSaveBoundaries && (
                      <button
                        type="button"
                        className="bt-btn bt-btn--primary bt-btn--sm"
                        disabled={boundaryBusy}
                        onClick={handleSaveTranslatedBoundary}
                      >
                        Save boundary
                      </button>
                    )}
                  </div>
                </div>
              )}

              {boundaries.length === 0 ? (
                <p className="bt-quiet-line">No saved Boundaries yet.</p>
              ) : (
                <ul className="bt-guard-rules-list">
                  {boundaries.map((rule) => (
                    <li key={rule.id} className="bt-guard-rule-row">
                      <span
                        className={`bt-guard-badge bt-guard-badge--${
                          rule.effect === 'forbid' ? 'danger' : 'ok'
                        }`}
                      >
                        {rule.effect}
                      </span>
                      <span className="bt-chip bt-mono">{rule.action}</span>
                      <span className="bt-guard-pattern">{rule.name}</span>
                      {onSaveBoundaries && (
                        <button
                          type="button"
                          className="bt-icon-btn bt-icon-btn--danger"
                          aria-label={`Remove boundary ${rule.name}`}
                          title="Remove boundary"
                          onClick={() => handleRemoveBoundary(rule.id)}
                        >
                          <TrashSimple size={13} />
                        </button>
                      )}
                    </li>
                  ))}
                </ul>
              )}
            </div>
          )}

          {guardTab === 'whatif' && (
            <div className="bt-guard-panel">
              <p className="bt-section-hint">
                Simulate an action across Boundaries, Safety Guard, and semantic approval rules without running it.
              </p>
              <form className="bt-form-stack" onSubmit={handleRunWhatIf}>
                <div className="bt-form-grid">
                  <div className="bt-field">
                    <span>Action intent</span>
                    <button
                      ref={whatIfActionBtnRef}
                      type="button"
                      className="dv-select"
                      data-picker="bot-whatif-action"
                      aria-haspopup="listbox"
                      aria-expanded={whatIfActionPicker}
                      onClick={() => setWhatIfActionPicker((open) => !open)}
                    >
                      <span className="bt-mono">{whatIfForm.action}</span>
                      <CaretDown size={11} aria-hidden="true" />
                    </button>
                  </div>
                  <label className="bt-field">
                    <span>Tool name</span>
                    <input
                      type="text"
                      className="bt-mono-input"
                      value={whatIfForm.tool_name}
                      onChange={(e) => setWhatIfForm({ ...whatIfForm, tool_name: e.target.value })}
                      placeholder="bash"
                      spellCheck={false}
                    />
                  </label>
                  <label className="bt-field">
                    <span>Command or target</span>
                    <input
                      type="text"
                      className="bt-mono-input"
                      value={whatIfForm.command_or_target}
                      onChange={(e) =>
                        setWhatIfForm({ ...whatIfForm, command_or_target: e.target.value })
                      }
                      dir="ltr" placeholder="git push --force origin main"
                      spellCheck={false}
                    />
                  </label>
                  <label className="bt-field">
                    <span>Host (optional)</span>
                    <input
                      type="text"
                      className="bt-mono-input"
                      value={whatIfForm.host}
                      onChange={(e) => setWhatIfForm({ ...whatIfForm, host: e.target.value })}
                      placeholder="api.stripe.com"
                      spellCheck={false}
                    />
                  </label>
                </div>

                <div className="bt-section-bar">
                  <label className="bt-inline-toggle">
                    <Toggle
                      checked={whatIfForm.unattended}
                      onChange={() =>
                        setWhatIfForm({ ...whatIfForm, unattended: !whatIfForm.unattended })
                      }
                      label="Simulate unattended routine run"
                    />
                    <span>Unattended routine (nobody watching)</span>
                  </label>
                  <button
                    type="submit"
                    className="bt-btn bt-btn--sm"
                    disabled={!whatIfForm.tool_name.trim() || whatIfBusy || !onCheckWhatIf}
                  >
                    <Flask size={12} aria-hidden="true" />
                    {whatIfBusy ? 'Checking...' : 'Run What-If'}
                  </button>
                </div>
              </form>

              {whatIfActionPicker && (
                <PickerMenu
                  label="Choose action intent"
                  hideSearch
                  compact
                  items={BOUNDARY_ACTIONS.map((action) => ({ id: action, name: action }))}
                  selectedId={whatIfForm.action}
                  anchor={anchorFor(whatIfActionBtnRef)}
                  opener={whatIfActionBtnRef.current}
                  onChoose={(id) => {
                    setWhatIfForm({ ...whatIfForm, action: id })
                    setWhatIfActionPicker(false)
                  }}
                  onClose={() => setWhatIfActionPicker(false)}
                />
              )}

              {whatIfResult?.final_verdict && (
                <div className="bt-whatif-result" role="status">
                  <div className="bt-subcard-head">
                    <span
                      className={`bt-guard-badge bt-guard-badge--${verdictTone(
                        whatIfResult.final_verdict.verdict,
                      )}`}
                    >
                      {verdictLabel(whatIfResult.final_verdict.verdict)}
                    </span>
                    <span className="bt-card-copy">{whatIfResult.final_verdict.reason}</span>
                  </div>
                  {Array.isArray(whatIfResult.layers) && whatIfResult.layers.length > 0 && (
                    <ul className="bt-whatif-layers">
                      {whatIfResult.layers.map((layer, idx) => (
                        <li key={`${layer.layer}-${idx}`}>
                          <span className="bt-mono">{layer.layer}</span>
                          <span className="bt-sep" aria-hidden="true">·</span>
                          <span>{layer.outcome}</span>
                          <span className="bt-sep" aria-hidden="true">·</span>
                          <span>{layer.detail}</span>
                        </li>
                      ))}
                    </ul>
                  )}
                </div>
              )}
            </div>
          )}
        </section>
      )}

      {totalNeedsYou === 0 && active.length === 0 && (
        <section className="bt-section" aria-label="Activity">
          <div className="bt-section-head"><h2>Activity</h2></div>
          <p className="bt-quiet-line">
            {closed.length === 0
              ? 'No open threads or requests for approval.'
              : `No open threads. ${closed.length} completed.`}
          </p>
        </section>
      )}

      {totalNeedsYou > 0 && <section className="bt-section" aria-label={`Needs You, ${totalNeedsYou}`}>
        <div className="bt-section-head">
          <h2>Needs you</h2>
          <span className="bt-count is-accent">{totalNeedsYou}</span>
        </div>
        <div className="bt-stack">
          {openQuestions.map((q) => {
            const replies =
              Array.isArray(q.suggested_replies) && q.suggested_replies.length > 0
                ? q.suggested_replies
                : DEFAULT_QUICK_REPLIES
            const draft = questionDrafts[q.id] ?? ''
            const stamp = formatStamp(q.created_at)
            return (
              <article key={q.id} className="bt-thread-card bt-thread-card--needs">
                <div className="bt-card-head">
                  <span className="bt-card-title pv">{q.question}</span>
                  {onDismissQuestion && (
                    <button
                      type="button"
                      className="bt-icon-btn"
                      title="Dismiss question"
                      aria-label={`Dismiss question: ${q.question}`}
                      onClick={() => onDismissQuestion(config.id, q.id)}
                    >
                      <X size={12} />
                    </button>
                  )}
                </div>
                <div className="bt-inline-meta">
                  <span className="bt-guard-badge bt-guard-badge--accent">Question</span>
                  {stamp && <span className="bt-time">{stamp}</span>}
                </div>
                <div className="bt-quick-chips" role="group" aria-label="Suggested replies">
                  {replies.map((label) => (
                    <button
                      key={label}
                      type="button"
                      className="bt-reply-chip"
                      onClick={() => submitQuestionReply(q.id, label)}
                    >
                      {label}
                    </button>
                  ))}
                </div>
                <form
                  className="bt-reply-form"
                  onSubmit={(e) => {
                    e.preventDefault()
                    submitQuestionReply(q.id, draft)
                  }}
                >
                  <input
                    type="text"
                    value={draft}
                    onChange={(e) =>
                      setQuestionDrafts({ ...questionDrafts, [q.id]: e.target.value })
                    }
                    placeholder="Answer this question..."
                    aria-label={`Answer ${q.question}`}
                  />
                  <button
                    type="submit"
                    className="bt-icon-btn"
                    disabled={!draft.trim()}
                    title="Send answer"
                    aria-label="Send answer"
                  >
                    <PaperPlaneTilt className="rtl-flip" size={13} weight="bold" />
                  </button>
                </form>
              </article>
            )
          })}

          {needsYou.map((thread) => {
            const replies =
              Array.isArray(thread.quick_replies) && thread.quick_replies.length > 0
                ? thread.quick_replies
                : DEFAULT_QUICK_REPLIES
            const guardMeta = thread.guard_action ? GUARD_ACTIONS[thread.guard_action] : null
            const draft = replyDrafts[thread.id] ?? ''
            const stamp = formatStamp(thread.updated_at)
            return (
              <article key={thread.id} className="bt-thread-card bt-thread-card--needs">
                <div className="bt-card-head">
                  <span className="bt-card-title pv">{thread.title}</span>
                  <button
                    type="button"
                    className="bt-icon-btn"
                    title="Mark closed"
                    aria-label={`Close ${thread.title}`}
                    onClick={() => onCloseThread(config.id, thread.id)}
                  >
                    <X size={12} />
                  </button>
                </div>
                {thread.summary && <p className="bt-card-copy pv">{thread.summary}</p>}
                <div className="bt-inline-meta">
                  {guardMeta && (
                    <span className={`bt-guard-badge bt-guard-badge--${guardMeta.tone}`}>
                      {guardMeta.label}
                    </span>
                  )}
                  {thread.connector && <span>{connectorLabel(thread.connector)}</span>}
                  {thread.requester && <span className="pv">by {thread.requester}</span>}
                  {stamp && <span className="bt-time">{stamp}</span>}
                </div>
                <div className="bt-quick-chips" role="group" aria-label="Quick replies">
                  {replies.map((label) => (
                    <button
                      key={label}
                      type="button"
                      className="bt-reply-chip"
                      onClick={() => submitReply(thread.id, label)}
                    >
                      {label}
                    </button>
                  ))}
                </div>
                <form
                  className="bt-reply-form"
                  onSubmit={(e) => {
                    e.preventDefault()
                    submitReply(thread.id, draft)
                  }}
                >
                  <input
                    type="text"
                    value={draft}
                    onChange={(e) =>
                      setReplyDrafts({ ...replyDrafts, [thread.id]: e.target.value })
                    }
                    placeholder="Write a reply..."
                    aria-label={`Reply to ${thread.title}`}
                  />
                  <button
                    type="submit"
                    className="bt-icon-btn"
                    disabled={!draft.trim()}
                    title="Send reply"
                    aria-label="Send reply"
                  >
                    <PaperPlaneTilt className="rtl-flip" size={13} weight="bold" />
                  </button>
                </form>
              </article>
            )
          })}
        </div>
      </section>}

      {active.length > 0 && <section className="bt-section" aria-label={`Open work, ${active.length}`}>
        <div className="bt-section-head">
          <h2>Open work</h2>
          {active.length > 0 && <span className="bt-count">{active.length}</span>}
        </div>
        <div className="bt-list">
          {active.map((thread) => {
            const stamp = formatStamp(thread.updated_at)
            const running = thread.status === 'in_progress'
            return (
              <div key={thread.id} className="bt-list-row">
                <div className="bt-list-copy">
                  <span className="bt-list-title-row">
                    <span className={`bt-dot${running ? ' is-active' : ''}`} aria-hidden="true" />
                    <span className="bt-list-name pv">{thread.title}</span>
                  </span>
                  <span className="bt-list-meta">
                    <span>{running ? 'In progress' : 'Waiting'}</span>
                    {thread.connector && (
                      <>
                        <span className="bt-sep" aria-hidden="true">·</span>
                        <span>{connectorLabel(thread.connector)}</span>
                      </>
                    )}
                    {stamp && (
                      <>
                        <span className="bt-sep" aria-hidden="true">·</span>
                        <span>{stamp}</span>
                      </>
                    )}
                    {thread.last_reply && (
                      <>
                        <span className="bt-sep" aria-hidden="true">·</span>
                        <span className="pv">{thread.last_reply}</span>
                      </>
                    )}
                  </span>
                </div>
                <button
                  type="button"
                  className="bt-icon-btn"
                  title="Mark closed"
                  aria-label={`Close ${thread.title}`}
                  onClick={() => onCloseThread(config.id, thread.id)}
                >
                  <Check size={13} />
                </button>
              </div>
            )
          })}
        </div>
      </section>}

      {(automations.length > 0 || suggestions.length > 0) && <section className="bt-section" aria-label="Automations and Suggestions">
        <div className="bt-section-head">
          <h2>Automations and suggestions</h2>
          {automations.length > 0 && <span className="bt-count">{automations.length}</span>}
        </div>

        <div className="bt-list">
          {automations.map((auto) => (
            <div key={auto.id} className="bt-list-row">
              <div className="bt-list-copy">
                <span className="bt-list-name pv">{auto.name}</span>
                <span className="bt-list-meta">
                  <span className="bt-mono">{auto.schedule_or_event || auto.trigger_type}</span>
                  {auto.prompt && (
                    <>
                      <span className="bt-sep" aria-hidden="true">·</span>
                      <span className="pv">{auto.prompt}</span>
                    </>
                  )}
                </span>
              </div>
              <Toggle
                checked={!auto.paused}
                onChange={() => onToggleAutomation(config.id, auto.id)}
                label={`${auto.paused ? 'Resume' : 'Pause'} ${auto.name}`}
                title={auto.paused ? 'Paused - click to enable' : 'Enabled - click to pause'}
              />
            </div>
          ))}

          {suggestions.map((item) => (
            <div key={item.id} className="bt-list-row">
              <div className="bt-list-copy">
                <span className="bt-list-name">{item.title}</span>
                {item.detail && <span className="bt-list-meta">{item.detail}</span>}
              </div>
              <div className="bt-list-trailing">
                {item.action_kind === 'connectors' ? (
                  <button
                    type="button"
                    className="bt-btn bt-btn--sm"
                    onClick={() => onEdit('connectors')}
                  >
                    <Plugs size={12} aria-hidden="true" />
                    Connectors
                  </button>
                ) : (
                  <button
                    type="button"
                    className="bt-btn bt-btn--sm"
                    onClick={() => onPromoteSuggestion(config.id, item.id)}
                  >
                    Add paused rule
                  </button>
                )}
                <button
                  type="button"
                  className="bt-icon-btn"
                  aria-label={`Dismiss ${item.title}`}
                  title="Dismiss"
                  onClick={() => onDismissSuggestion(config.id, item.id)}
                >
                  <X size={12} />
                </button>
              </div>
            </div>
          ))}
        </div>
      </section>}


      {/* Instructions & Memory (collapsed previews on demand) */}
      <section className="bt-section" aria-label="Files">
        <div className="bt-section-head">
          <h2>Files</h2>
        </div>
        <div className="bt-list">
          <div className="bt-doc-item">
            <div className="bt-list-row">
              <button
                type="button"
                className="bt-list-main"
                aria-expanded={openDoc === 'soul'}
                onClick={() => setOpenDoc(openDoc === 'soul' ? null : 'soul')}
              >
                {openDoc === 'soul' ? (
                  <CaretDown size={12} weight="bold" aria-hidden="true" />
                ) : (
                  <CaretRight className="rtl-flip" size={12} weight="bold" aria-hidden="true" />
                )}
                <FileText size={14} className="bt-doc-icon" aria-hidden="true" />
                <span className="bt-list-copy">
                  <span className="bt-list-name">Instructions</span>
                  <span className="bt-list-meta">SOUL.md</span>
                </span>
              </button>
              <button type="button" className="bt-btn bt-btn--sm" onClick={() => onEdit('soul')}>
                Edit
              </button>
            </div>
            {openDoc === 'soul' && (
              <pre className="bt-file-preview pv">{previewSnippet(bot.soul_md)}</pre>
            )}
          </div>

          <div className="bt-doc-item">
            <div className="bt-list-row">
              <button
                type="button"
                className="bt-list-main"
                aria-expanded={openDoc === 'memory'}
                onClick={() => setOpenDoc(openDoc === 'memory' ? null : 'memory')}
              >
                {openDoc === 'memory' ? (
                  <CaretDown size={12} weight="bold" aria-hidden="true" />
                ) : (
                  <CaretRight className="rtl-flip" size={12} weight="bold" aria-hidden="true" />
                )}
                <Brain size={14} className="bt-doc-icon" aria-hidden="true" />
                <span className="bt-list-copy">
                  <span className="bt-list-name">Memory</span>
                  <span className="bt-list-meta">{memoryModeLabel(config.memory_mode)}</span>
                </span>
              </button>
              <div className="bt-list-trailing">
                {snapshots.length > 0 && (
                  <button
                    type="button"
                    className="bt-btn bt-btn--sm"
                    onClick={() => onUndoMemory(config.id)}
                    title={`Restore ${snapshots[0].id}`}
                  >
                    <ArrowCounterClockwise size={12} aria-hidden="true" />
                    Undo
                  </button>
                )}
                <button type="button" className="bt-btn bt-btn--sm" onClick={() => onEdit('memory')}>
                  {snapshots.length > 0 ? `History (${snapshots.length})` : 'Edit'}
                </button>
              </div>
            </div>
            {openDoc === 'memory' && (
              <pre className="bt-file-preview pv">
                {config.memory_mode === 'harness_native'
                  ? 'Injected MEMORY.md is off while App native memory is selected.'
                  : previewSnippet(bot.memory_md)}
              </pre>
            )}
          </div>
        </div>
      </section>
      <footer className="bt-home-footer">
        {onResetMemory && (
          resetArmed ? (
            <button
              type="button"
              className="bt-btn bt-btn--danger bt-btn--sm"
              autoFocus
              onBlur={() => setArmedReset(clearRow())}
              onKeyDown={(e) => {
                if (e.key === 'Escape') {
                  e.preventDefault()
                  setArmedReset(clearRow())
                }
              }}
              onClick={() => {
                setArmedReset(clearRow())
                onResetMemory(config.id)
              }}
            >
              Confirm reset memory
            </button>
          ) : (
            <button
              type="button"
              className="bt-text-btn"
              onClick={() => {
                setArmedDelete(clearRow())
                setArmedReset(armRow(armedReset, config.id))
              }}
            >
              <ArrowCounterClockwise size={14} aria-hidden="true" /> Reset memory
            </button>
          )
        )}
        {armed ? (
          <button type="button" className="bt-btn bt-btn--danger bt-btn--sm" autoFocus
            onBlur={() => setArmedDelete(clearRow())}
            onKeyDown={(e) => {
              if (e.key === 'Escape') {
                e.preventDefault()
                setArmedDelete(clearRow())
              }
            }}
            onClick={() => { setArmedDelete(clearRow()); onDelete(config.id) }}>
            Confirm delete
          </button>
        ) : (
          <button
            type="button"
            className="bt-text-btn"
            onClick={() => {
              setArmedReset(clearRow())
              setArmedDelete(armRow(armedDelete, config.id))
            }}
          >
            <TrashSimple size={15} aria-hidden="true" /> Delete bot
          </button>
        )}
      </footer>
    </div>
  )
}

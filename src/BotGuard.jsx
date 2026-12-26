// Safety Guard for one bot: its rules and their order, the boundaries every
// bot keeps, a dry run of an action, and the audit file.

import { useEffect, useRef, useState } from 'react'
import { CaretDown, DownloadSimple, Flask, Plus, TrashSimple } from '@phosphor-icons/react'
import PickerMenu from './PickerMenu.jsx'
import Toggle from './Toggle.jsx'
import {
  BOUNDARY_ACTIONS, GUARD_ACTIONS, GUARD_PRECEDENCE, GUARD_RULE_KINDS, connectorLabel, requiresExternalExposureWarning, slugifyBotId,
} from './bots.js'
import { errorCopy } from './error-copy.js'

const GUARD_TABS = [
  { id: 'rules', label: 'Rules' },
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

export default function BotGuard({
  bot, onSaveGuardRules = null, onListBoundaries = null, onSaveBoundaries = null, onTranslateBoundary = null,
  onCheckWhatIf = null, onExportAuditCsv = null,
}) {
  const config = bot.config
  const guardRules = bot.guard_rules ?? []
  const enabledConnectors = (bot.connectors?.connectors ?? []).filter((entry) => entry.enabled)
  const showExposureWarning = requiresExternalExposureWarning(config.permission_mode) && enabledConnectors.length > 0
  const whatIfActionBtnRef = useRef(null)
  const [guardTab, setGuardTab] = useState('rules')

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

  useEffect(() => {
    if (guardTab !== 'boundaries' || boundariesLoaded || !onListBoundaries) return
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
  }, [guardTab, boundariesLoaded, onListBoundaries])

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
    <div className="bp-guard">
      {showExposureWarning && (
        <p className="bt-alert" role="alert">
          Full access is on with {enabledConnectors.map((entry) => connectorLabel(entry.kind)).join(', ')} connected. Review who may
          use it under Connections, or switch to Ask for approval.
        </p>
      )}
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
                  placeholder="git push --force origin main"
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
      {onExportAuditCsv && (
        <button type="button" className="bt-btn bt-btn--sm bp-audit" disabled={auditBusy} onClick={handleExportAudit}>
          <DownloadSimple size={12} aria-hidden="true" />
          {auditBusy ? 'Exporting...' : 'Audit CSV'}
        </button>
      )}
    </div>
  )
}

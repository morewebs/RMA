// Declarative ACP App configuration section (`acp-harnesses.json`): 4 built-in
// presets with 1-click add, custom entry form validating against reserved
// built-in App ids and safe command/args/env rules, and JSON export/import.

import { useCallback, useMemo, useRef, useState } from 'react'
import {
  Check,
  Code,
  Copy,
  PencilSimple,
  Plus,
  TrashSimple,
  UploadSimple,
  X,
} from '@phosphor-icons/react'
import { HarnessMark } from './brand-marks.jsx'
import { errorCopy } from './error-copy.js'
import { armRow, clearRow, rowIsArmed } from './row-confirm.js'
import {
  ACP_HARNESSES_FILE,
  ACP_PRESETS,
  RESERVED_APP_IDS,
  exportAcpConfigJson,
  formatAcpArgsText,
  formatAcpEnvText,
  importAcpConfigJson,
  loadLocalAcpConfigs,
  parseAcpArgsText,
  parseAcpEnvText,
  saveLocalAcpConfigs,
  validateAcpConfig,
} from './acp-manager.js'
import './overhaul-panels.css'

const EMPTY_FORM = {
  id: '',
  label: '',
  command: '',
  argsText: 'acp',
  envText: '',
  icon: '',
}

export default function AcpManagerSection({
  initialConfigs = null,
  onConfigsChange = null,
}) {
  const [configs, setConfigs] = useState(() =>
    Array.isArray(initialConfigs) ? initialConfigs : loadLocalAcpConfigs(),
  )
  const configsRef = useRef(configs)
  configsRef.current = configs

  const [storageWarning, setStorageWarning] = useState(false)
  const [error, setError] = useState(null)
  const [notice, setNotice] = useState(null)
  const [formOpen, setFormOpen] = useState(false)
  const [editingId, setEditingId] = useState(null)
  const [form, setForm] = useState(EMPTY_FORM)
  const [fieldErrors, setFieldErrors] = useState({})
  const [armedRemove, setArmedRemove] = useState(null)
  const [jsonOpen, setJsonOpen] = useState(false)
  const [importDraft, setImportDraft] = useState('')
  const [importError, setImportError] = useState(null)

  const commitConfigs = useCallback(
    (next) => {
      configsRef.current = next
      setConfigs(next)
      const saved = saveLocalAcpConfigs(next)
      setStorageWarning(!saved)
      onConfigsChange?.(next)
    },
    [onConfigsChange],
  )

  const configuredIds = useMemo(() => new Set(configs.map((entry) => entry.id)), [configs])
  const exportedJson = useMemo(() => exportAcpConfigJson(configs, { wrapped: true }), [configs])

  const handleAddPreset = (preset) => {
    setError(null)
    setNotice(null)
    if (configsRef.current.some((entry) => entry.id === preset.id)) return
    const nextEntry = {
      id: preset.id,
      label: preset.label,
      command: preset.command,
      args: [...preset.args],
      env: { ...preset.env },
      icon: preset.icon,
    }
    const checked = validateAcpConfig(
      nextEntry,
      configsRef.current.map((entry) => entry.id),
    )
    if (!checked.ok) {
      setError(checked.error)
      return
    }
    commitConfigs([...configsRef.current, checked.config])
    setNotice(`Added ${preset.label} preset.`)
  }

  const openNewForm = () => {
    setEditingId(null)
    setForm(EMPTY_FORM)
    setFieldErrors({})
    setError(null)
    setFormOpen(true)
  }

  const openEditForm = (entry) => {
    setEditingId(entry.id)
    setForm({
      id: entry.id,
      label: entry.label,
      command: entry.command,
      argsText: formatAcpArgsText(entry.args),
      envText: formatAcpEnvText(entry.env),
      icon: entry.icon ?? '',
    })
    setFieldErrors({})
    setError(null)
    setFormOpen(true)
  }

  const handleSubmitForm = (e) => {
    e.preventDefault()
    setError(null)
    setNotice(null)
    const parsedArgs = parseAcpArgsText(form.argsText)
    if (!parsedArgs.ok) {
      setFieldErrors({ args: parsedArgs.error })
      return
    }
    const parsedEnv = parseAcpEnvText(form.envText)
    if (!parsedEnv.ok) {
      setFieldErrors({ env: parsedEnv.error })
      return
    }
    const otherIds = configsRef.current
      .filter((entry) => entry.id !== editingId)
      .map((entry) => entry.id)

    const checked = validateAcpConfig(
      {
        id: form.id,
        label: form.label,
        command: form.command,
        args: parsedArgs.args,
        env: parsedEnv.env,
        icon: form.icon || null,
      },
      otherIds,
    )
    if (!checked.ok) {
      setFieldErrors(checked.errors)
      return
    }

    const next = editingId
      ? configsRef.current.map((entry) => (entry.id === editingId ? checked.config : entry))
      : [...configsRef.current, checked.config]

    commitConfigs(next)
    setFormOpen(false)
    setEditingId(null)
    setForm(EMPTY_FORM)
    setFieldErrors({})
    setNotice(editingId ? `Updated ${checked.config.label}.` : `Added ${checked.config.label}.`)
  }

  const handleRemove = (id) => {
    setArmedRemove(clearRow())
    const next = configsRef.current.filter((entry) => entry.id !== id)
    commitConfigs(next)
    if (editingId === id) {
      setFormOpen(false)
      setEditingId(null)
    }
    setNotice(`Removed ACP App '${id}'.`)
  }

  const handleCopyJson = async () => {
    setError(null)
    try {
      if (typeof navigator !== 'undefined' && navigator.clipboard?.writeText) {
        await navigator.clipboard.writeText(exportedJson)
        setNotice(`Copied ${ACP_HARNESSES_FILE} JSON to clipboard.`)
      } else {
        setNotice('Clipboard access is unavailable in this environment.')
      }
    } catch (err) {
      setError(errorCopy(err))
    }
  }

  const handleImportJson = () => {
    setImportError(null)
    setNotice(null)
    const parsed = importAcpConfigJson(importDraft)
    if (!parsed.ok) {
      setImportError(parsed.error)
      return
    }
    commitConfigs(parsed.configs)
    setImportDraft('')
    setNotice(`Imported ${parsed.configs.length} ACP App entries.`)
  }

  return (
    <section className="op-section" aria-label="ACP Apps">
      <header className="op-section-head">
        <div>
          <h2>ACP Apps</h2>
          <p>
            Configure external Agent Client Protocol Apps stored in{' '}
            <code>{ACP_HARNESSES_FILE}</code>. Built-in App ids ({RESERVED_APP_IDS.join(', ')}) are
            reserved.
          </p>
        </div>
        <div className="op-btn-row">
          <button
            type="button"
            className="op-btn op-btn--sm"
            aria-expanded={jsonOpen}
            onClick={() => {
              setImportError(null)
              setJsonOpen((open) => !open)
            }}
          >
            <Code size={13} aria-hidden="true" />
            {jsonOpen ? 'Hide JSON' : 'JSON preview'}
          </button>
          <button
            type="button"
            className="op-btn op-btn--primary op-btn--sm"
            onClick={() => (formOpen ? setFormOpen(false) : openNewForm())}
          >
            <Plus size={13} weight="bold" aria-hidden="true" />
            {formOpen ? 'Close form' : 'Add custom App'}
          </button>
        </div>
      </header>

      {storageWarning && (
        <p className="op-notice" role="status">
          Could not save ACP App entries to local storage. Export the JSON preview to keep your
          changes.
        </p>
      )}
      {notice && (
        <div className="op-notice op-notice--ok" role="status">
          <span>{notice}</span>
          <button
            type="button"
            className="op-icon-btn"
            onClick={() => setNotice(null)}
            aria-label="Dismiss notice"
          >
            <X size={12} weight="bold" />
          </button>
        </div>
      )}
      {error && (
        <p className="op-error" role="alert">
          {error}
        </p>
      )}

      <div className="op-block">
        <div className="op-block-label">Built-in presets</div>
        <div className="op-preset-grid">
          {ACP_PRESETS.map((preset) => {
            const added = configuredIds.has(preset.id)
            return (
              <div key={preset.id} className="op-preset-card">
                <div className="op-preset-top">
                  <HarnessMark harness={preset.icon || preset.id} size={16} />
                  <div className="op-preset-meta">
                    <span className="op-row-title">{preset.label}</span>
                    <span className="op-hint op-mono">
                      {preset.command} {preset.args.join(' ')}
                    </span>
                  </div>
                </div>
                {added ? (
                  <span className="op-chip is-ok">
                    <Check size={11} weight="bold" aria-hidden="true" />
                    Added
                  </span>
                ) : (
                  <button
                    type="button"
                    className="op-btn op-btn--sm"
                    onClick={() => handleAddPreset(preset)}
                  >
                    <Plus size={12} weight="bold" aria-hidden="true" />
                    Add preset
                  </button>
                )}
              </div>
            )
          })}
        </div>
      </div>

      {formOpen && (
        <form className="op-card op-form" onSubmit={handleSubmitForm}>
          <div className="op-card-head">
            <h3>{editingId ? `Edit ${editingId}` : 'Add custom ACP App'}</h3>
            <button
              type="button"
              className="op-icon-btn"
              onClick={() => {
                setFormOpen(false)
                setEditingId(null)
              }}
              aria-label="Close ACP App form"
            >
              <X size={14} weight="bold" />
            </button>
          </div>

          <div className="op-grid-2">
            <label className="op-field">
              <span>App ID</span>
              <input
                type="text"
                className="op-mono"
                value={form.id}
                onChange={(e) => {
                  setFieldErrors((prev) => ({ ...prev, id: undefined }))
                  setForm({ ...form, id: e.target.value })
                }}
                placeholder="my-acp-app"
                spellCheck={false}
              />
              {fieldErrors.id && <span className="op-field-err">{fieldErrors.id}</span>}
            </label>

            <label className="op-field">
              <span>Display label</span>
              <input
                type="text"
                value={form.label}
                onChange={(e) => {
                  setFieldErrors((prev) => ({ ...prev, label: undefined }))
                  setForm({ ...form, label: e.target.value })
                }}
                placeholder="My ACP App"
              />
              {fieldErrors.label && <span className="op-field-err">{fieldErrors.label}</span>}
            </label>
          </div>

          <div className="op-grid-2">
            <label className="op-field">
              <span>Command (executable or absolute path)</span>
              <input
                type="text"
                className="op-mono"
                value={form.command}
                onChange={(e) => {
                  setFieldErrors((prev) => ({ ...prev, command: undefined }))
                  setForm({ ...form, command: e.target.value })
                }}
                placeholder="cursor-agent or /usr/local/bin/my-agent"
                spellCheck={false}
              />
              {fieldErrors.command && <span className="op-field-err">{fieldErrors.command}</span>}
            </label>

            <label className="op-field">
              <span>Arguments (optional)</span>
              <input
                type="text"
                className="op-mono"
                value={form.argsText}
                onChange={(e) => {
                  setFieldErrors((prev) => ({ ...prev, args: undefined }))
                  setForm({ ...form, argsText: e.target.value })
                }}
                placeholder="acp --stdio"
                spellCheck={false}
              />
              {fieldErrors.args && <span className="op-field-err">{fieldErrors.args}</span>}
            </label>
          </div>

          <div className="op-grid-2">
            <label className="op-field">
              <span>Environment variables (KEY=VALUE per line)</span>
              <textarea
                className="op-mono"
                rows={3}
                value={form.envText}
                onChange={(e) => {
                  setFieldErrors((prev) => ({ ...prev, env: undefined }))
                  setForm({ ...form, envText: e.target.value })
                }}
                placeholder="ACP_LOG_LEVEL=info"
                spellCheck={false}
              />
              {fieldErrors.env && <span className="op-field-err">{fieldErrors.env}</span>}
            </label>

            <label className="op-field">
              <span>Icon key (optional)</span>
              <input
                type="text"
                className="op-mono"
                value={form.icon}
                onChange={(e) => {
                  setFieldErrors((prev) => ({ ...prev, icon: undefined }))
                  setForm({ ...form, icon: e.target.value })
                }}
                placeholder="cursor"
                spellCheck={false}
              />
              {fieldErrors.icon && <span className="op-field-err">{fieldErrors.icon}</span>}
            </label>
          </div>

          <div className="op-form-foot">
            <span className="op-hint">
              Commands are validated locally against the daemon&apos;s ACP security rules.
            </span>
            <div className="op-btn-row">
              <button
                type="button"
                className="op-btn op-btn--sm"
                onClick={() => {
                  setFormOpen(false)
                  setEditingId(null)
                }}
              >
                Cancel
              </button>
              <button type="submit" className="op-btn op-btn--primary op-btn--sm">
                {editingId ? 'Save changes' : 'Add ACP App'}
              </button>
            </div>
          </div>
        </form>
      )}

      <div className="op-block">
        <div className="op-block-label">Configured ACP Apps ({configs.length})</div>
        {configs.length === 0 ? (
          <div className="op-empty-box op-empty-box--compact">
            <p>
              No ACP Apps configured yet. Add one of the four presets above or register a custom
              command.
            </p>
          </div>
        ) : (
          <ul className="op-list" aria-label="Configured ACP Apps">
            {configs.map((entry) => {
              const envCount = Object.keys(entry.env ?? {}).length
              const armed = rowIsArmed(armedRemove, entry.id)
              return (
                <li key={entry.id} className="op-list-item">
                  <div className="op-row-main">
                    <div className="op-row-lead">
                      <HarnessMark harness={entry.icon || entry.id} size={16} />
                      <div className="op-row-copy">
                        <div className="op-meta-row">
                          <span className="op-row-title pv">{entry.label}</span>
                          <span className="op-chip op-mono">{entry.id}</span>
                          {envCount > 0 && (
                            <span className="op-chip">
                              {envCount} env {envCount === 1 ? 'var' : 'vars'}
                            </span>
                          )}
                        </div>
                        <span className="op-row-desc op-mono pv">
                          {entry.command}
                          {entry.args?.length ? ` ${formatAcpArgsText(entry.args)}` : ''}
                        </span>
                      </div>
                    </div>

                    <div className="op-row-trailing">
                      <button
                        type="button"
                        className="op-icon-btn"
                        aria-label={`Edit ${entry.label}`}
                        title="Edit ACP App"
                        onClick={() => openEditForm(entry)}
                      >
                        <PencilSimple size={13} />
                      </button>
                      {armed ? (
                        <button
                          type="button"
                          className="op-btn op-btn--danger op-btn--xs"
                          autoFocus
                          onBlur={() => setArmedRemove(clearRow())}
                          onKeyDown={(e) => {
                            if (e.key === 'Escape') {
                              e.preventDefault()
                              setArmedRemove(clearRow())
                            }
                          }}
                          onClick={() => handleRemove(entry.id)}
                        >
                          Remove?
                        </button>
                      ) : (
                        <button
                          type="button"
                          className="op-icon-btn op-icon-btn--danger"
                          aria-label={`Remove ${entry.label}`}
                          title="Remove ACP App"
                          onClick={() => setArmedRemove(armRow(armedRemove, entry.id))}
                        >
                          <TrashSimple size={13} />
                        </button>
                      )}
                    </div>
                  </div>
                </li>
              )
            })}
          </ul>
        )}
      </div>

      {jsonOpen && (
        <div className="op-card op-json-panel">
          <div className="op-card-head">
            <h3>
              <code>{ACP_HARNESSES_FILE}</code> export &amp; import
            </h3>
            <button type="button" className="op-btn op-btn--sm" onClick={handleCopyJson}>
              <Copy size={12} aria-hidden="true" />
              Copy JSON
            </button>
          </div>
          <pre className="op-code-preview">{exportedJson}</pre>

          <label className="op-field">
            <span>Import JSON (bare array or wrapped object)</span>
            <textarea
              className="op-mono"
              rows={4}
              value={importDraft}
              onChange={(e) => {
                setImportError(null)
                setImportDraft(e.target.value)
              }}
              placeholder='[{"id": "cursor-agent", "label": "Cursor Agent", "command": "cursor-agent", "args": ["acp"]}]'
              spellCheck={false}
            />
          </label>
          {importError && (
            <p className="op-error" role="alert">
              {importError}
            </p>
          )}
          <div className="op-form-foot">
            <span className="op-hint">
              Importing validates every entry before replacing the active list.
            </span>
            <button
              type="button"
              className="op-btn op-btn--primary op-btn--sm"
              onClick={handleImportJson}
              disabled={!importDraft.trim()}
            >
              <UploadSimple size={12} aria-hidden="true" />
              Import JSON
            </button>
          </div>
        </div>
      )}
    </section>
  )
}

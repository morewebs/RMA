// Declarative ACP App configuration section (`acp-harnesses.json`): compact
// quick-add presets, clean configured list, custom entry form, and tucked JSON
// export/import disclosure.

import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import {
  CaretLeft,
  Copy,
  PencilSimple,
  Plus,
  TrashSimple,
  UploadSimple,
  X,
} from '@phosphor-icons/react'
import { HarnessMark } from './brand-marks.jsx'
import { nativeAcp } from './harness-names.js'
import { useDialog } from './dialog-focus.js'
import { usePhoneLayout } from './phone-layout.js'
import { useBack } from './use-back.js'
import { errorCopy } from './error-copy.js'
import { armRow, clearRow, rowIsArmed } from './row-confirm.js'
import { useConsole } from './state/console.jsx'
import {
  ACP_HARNESSES_FILE,
  ACP_PRESETS,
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

function AcpEditor({ title, onClose, onSubmit, children }) {
  const phone = usePhoneLayout()
  const panelRef = useRef(null)
  useBack(true, onClose)
  useDialog(panelRef, onClose, { open: phone })
  const submit = (event) => {
    const form = event.currentTarget
    onSubmit(event)
    // On short screens the first invalid field can be far above Add App.
    requestAnimationFrame(() => {
      const field = form.querySelector('.op-field-err')?.closest('label')
      if (!field?.isConnected) return
      const details = field.closest('details')
      if (details) details.open = true
      field.control?.focus({ preventScroll: true })
      field.scrollIntoView({ block: 'center' })
    })
  }
  const form = (
    <form className="op-form" onSubmit={submit}>
      {!phone && <div className="op-card-head"><h3>{title}</h3></div>}
      {children}
    </form>
  )
  if (!phone) return form
  return (
    <div className="dv-modal-backdrop dv-hm-stack">
      <div className="dv-modal dv-apps-editor acp-editor" ref={panelRef} tabIndex={-1} role="dialog" aria-modal="true" aria-label={title}>
        <header className="dv-modal-head">
          <button type="button" className="dv-modal-close screen-back" aria-label="Back" onClick={onClose}><CaretLeft /></button>
          <h2 className="dv-modal-title">{title}</h2>
        </header>
        {form}
      </div>
    </div>
  )
}

export default function AcpManagerSection({
  deviceId = null,
  initialConfigs = null,
  onConfigsChange = null,
}) {
  const consoleState = useConsole()
  const api = consoleState?.apiFor ? consoleState.apiFor(deviceId) : consoleState?.api ?? null
  const refreshCapabilities = consoleState?.refreshCapabilities ?? null
  const [configs, setConfigs] = useState(() =>
    Array.isArray(initialConfigs) ? initialConfigs : loadLocalAcpConfigs(),
  )
  const configsRef = useRef(configs)
  configsRef.current = configs

  const [storageWarning, setStorageWarning] = useState(false)
  const [error, setError] = useState(null)
  const [notice, setNotice] = useState(null)
  const [formOpen, setFormOpen] = useState(false)
  const phone = usePhoneLayout()
  const closeForm = () => {
    setFormOpen(false)
    setEditingId(null)
  }
  const [editingId, setEditingId] = useState(null)
  const [form, setForm] = useState(EMPTY_FORM)
  const [fieldErrors, setFieldErrors] = useState({})
  const [armedRemove, setArmedRemove] = useState(null)
  const [importDraft, setImportDraft] = useState('')
  const [importError, setImportError] = useState(null)

  useEffect(() => {
    if (Array.isArray(initialConfigs) || !api?.listAcpHarnesses) return
    let cancelled = false
    api
      .listAcpHarnesses()
      .then((res) => {
        if (cancelled || !Array.isArray(res?.harnesses)) return
        configsRef.current = res.harnesses
        setConfigs(res.harnesses)
        saveLocalAcpConfigs(res.harnesses)
      })
      .catch((err) => {
        if (!cancelled) setError(errorCopy(err))
      })
    return () => {
      cancelled = true
    }
  }, [api, deviceId, initialConfigs])

  const commitConfigs = useCallback(
    (next) => {
      configsRef.current = next
      setConfigs(next)
      const saved = saveLocalAcpConfigs(next)
      setStorageWarning(!saved)
      onConfigsChange?.(next)
      if (api?.saveAcpHarnesses) {
        api
          .saveAcpHarnesses(next)
          .then(() => refreshCapabilities?.())
          .catch((err) => setError(errorCopy(err)))
      }
    },
    [api, onConfigsChange, refreshCapabilities],
  )

  const configuredIds = useMemo(() => new Set(configs.map((entry) => entry.id)), [configs])
  const availablePresets = useMemo(
    () => ACP_PRESETS.filter((preset) => !configuredIds.has(preset.id) && !nativeAcp(preset.id)),
    [configuredIds],
  )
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
    setNotice(`Added ${preset.label}.`)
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

    if (checked.config.id !== editingId && nativeAcp(checked.config.id)) {
      setFieldErrors({ id: 'This App is already built in. Choose a different ID for a custom command.' })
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
    setNotice(`Removed '${id}'.`)
  }

  const handleCopyJson = async () => {
    setError(null)
    try {
      if (typeof navigator !== 'undefined' && navigator.clipboard?.writeText) {
        await navigator.clipboard.writeText(exportedJson)
        setNotice(`Copied ${ACP_HARNESSES_FILE} JSON.`)
      } else {
        setNotice('Clipboard access is unavailable.')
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
          <p>External Agent Client Protocol Apps stored in <code>{ACP_HARNESSES_FILE}</code>.</p>
        </div>
        {(!formOpen || phone) && <button
          type="button"
          className="op-btn op-btn--primary op-btn--sm"
          onClick={openNewForm}
        >
          <Plus size={13} weight="bold" aria-hidden="true" />
          Add custom
        </button>}
      </header>

      {storageWarning && (
        <p className="op-notice" role="status">
          Could not save ACP entries to local storage. Export JSON below to keep changes.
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

      {availablePresets.length > 0 && (
        <div className="op-block">
          <div className="op-block-label">Quick add preset</div>
          <div className="op-preset-strip">
            {availablePresets.map((preset) => (
              <button
                key={preset.id}
                type="button"
                className="op-btn op-btn--sm"
                onClick={() => handleAddPreset(preset)}
                title={`${preset.command} ${preset.args.join(' ')}`}
              >
                <HarnessMark harness={preset.icon || preset.id} size={13} />
                <span>{preset.label}</span>
                <Plus size={11} weight="bold" aria-hidden="true" />
              </button>
            ))}
          </div>
        </div>
      )}

      {formOpen && (
        <AcpEditor title={editingId ? `Edit ${editingId}` : 'Add custom ACP App'} onClose={closeForm} onSubmit={handleSubmitForm}>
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
              <span>Display name</span>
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
              <span>Command</span>
              <input
                type="text"
                className="op-mono"
                value={form.command}
                onChange={(e) => {
                  setFieldErrors((prev) => ({ ...prev, command: undefined }))
                  setForm({ ...form, command: e.target.value })
                }}
                placeholder="cursor-agent"
                spellCheck={false}
              />
              {fieldErrors.command && <span className="op-field-err">{fieldErrors.command}</span>}
            </label>

            <label className="op-field">
              <span>Arguments</span>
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

          <details className="op-advanced">
            <summary>Environment &amp; icon</summary>
            <div className="op-grid-2">
              <label className="op-field">
                <span>Environment (KEY=VALUE per line)</span>
                <textarea
                  className="op-mono"
                  rows={2}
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
          </details>

          <div className="op-form-foot">
            <div className="op-btn-row">
              {!phone && <button
                type="button"
                className="op-btn op-btn--sm"
                onClick={closeForm}
              >
                Cancel
              </button>}
              <button type="submit" className="op-btn op-btn--primary op-btn--sm">
                {editingId ? 'Save' : 'Add App'}
              </button>
            </div>
          </div>
        </AcpEditor>
      )}

      <div className="op-block">
        <div className="op-block-label">Configured ({configs.length})</div>
        {configs.length === 0 ? (
          <p className="op-hint">No custom ACP Apps added yet.</p>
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
                        <span className="op-row-title pv">{entry.label}</span>
                        <span className="op-meta-row">
                          <span className="op-mono pv">
                            {entry.command}
                            {entry.args?.length ? ` ${formatAcpArgsText(entry.args)}` : ''}
                          </span>
                          {envCount > 0 && (
                            <span>
                              {envCount} env {envCount === 1 ? 'var' : 'vars'}
                            </span>
                          )}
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

      <details className="op-advanced">
        <summary>Import / export {ACP_HARNESSES_FILE}</summary>
        <div className="op-json-stack">
          <div className="op-card-head">
            <span className="op-hint">Current configuration JSON</span>
            <button type="button" className="op-btn op-btn--xs" onClick={handleCopyJson}>
              <Copy size={11} aria-hidden="true" />
              Copy
            </button>
          </div>
          <pre className="op-code-preview">{exportedJson}</pre>

          <label className="op-field">
            <span>Paste JSON to replace list</span>
            <textarea
              className="op-mono"
              rows={3}
              value={importDraft}
              onChange={(e) => {
                setImportError(null)
                setImportDraft(e.target.value)
              }}
              placeholder='[{"id": "my-cursor", "label": "Cursor Agent", "command": "cursor-agent", "args": ["acp"]}]'
              spellCheck={false}
            />
          </label>
          {importError && (
            <p className="op-error" role="alert">
              {importError}
            </p>
          )}
          <div className="op-form-foot">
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
      </details>
    </section>
  )
}

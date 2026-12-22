import { useCallback, useEffect, useMemo, useState } from 'react'
import { Check, Key, Plus, SignIn, SignOut, Trash, Warning } from '@phosphor-icons/react'
import AppProvidersEditor from './AppProvidersEditor.jsx'
import AppSelectField from './AppSelectField.jsx'
import {
  REDACTED_SECRET,
  buildSavePayload,
  cloneJson,
  formatLineList,
  getIn,
  isDraftDirty,
  parseCsvWords,
  parseLineList,
  setIn,
  validateJsonDraft,
} from './app-settings.js'
import { errorCopy } from './error-copy.js'

const TABS = [
  { id: 'providers', label: 'Models & Providers', short: 'Models' },
  { id: 'behavior', label: 'Context & Compaction', short: 'Context' },
  { id: 'auth', label: 'Auth & Accounts', short: 'Accounts' },
  { id: 'json', label: 'Advanced JSON', short: 'JSON' },
]

const OPENCODE_TOOLS = ['bash', 'edit', 'read', 'write', 'glob', 'grep', 'webfetch', 'websearch', 'task', 'mcp']

export default function AppSettingsPanel({ api, appId, appName, installed, onSignIn, onSaved, authRevision = 0 }) {
  const [tab, setTab] = useState('providers')
  const [loading, setLoading] = useState(true)
  const [loadError, setLoadError] = useState(null)
  const [view, setView] = useState(null)
  const [draftSettings, setDraftSettings] = useState({})
  const [draftModels, setDraftModels] = useState(null)
  const [rawSettingsText, setRawSettingsText] = useState('{}')
  const [rawModelsText, setRawModelsText] = useState('')
  const [rawError, setRawError] = useState(null)
  const [forceOverwrite, setForceOverwrite] = useState(false)
  const [saving, setSaving] = useState(false)
  const [saveNotice, setSaveNotice] = useState(null)
  const [authBusy, setAuthBusy] = useState(false)
  const [authNotice, setAuthNotice] = useState(null)

  const applyView = useCallback((data) => {
    const settingsObj = cloneJson(data?.settings ?? {})
    const modelsObj = data?.models_config ? cloneJson(data.models_config) : null
    setView(data)
    setDraftSettings(settingsObj)
    setDraftModels(modelsObj)
    setRawSettingsText(JSON.stringify(settingsObj, null, 2))
    setRawModelsText(modelsObj ? JSON.stringify(modelsObj, null, 2) : '')
    setRawError(null)
    setForceOverwrite(false)
  }, [])

  const load = useCallback(async () => {
    if (!api) return
    setLoading(true)
    setLoadError(null)
    try {
      const data = await api.harnessSettings(appId)
      applyView(data)
    } catch (err) {
      setLoadError(errorCopy(err))
    } finally {
      setLoading(false)
    }
  }, [api, appId, applyView])

  useEffect(() => {
    void load()
  }, [load, authRevision])

  const patchSettings = useCallback((path, value) => {
    setDraftSettings((prev) => {
      const next = setIn(prev, path, value)
      setRawSettingsText(JSON.stringify(next, null, 2))
      return next
    })
    setSaveNotice(null)
  }, [])

  const replaceBoth = useCallback(({ settings, modelsConfig }) => {
    setDraftSettings(settings)
    setRawSettingsText(JSON.stringify(settings, null, 2))
    if (appId === 'pi') {
      const nextModels = modelsConfig ?? { providers: {} }
      setDraftModels(nextModels)
      setRawModelsText(JSON.stringify(nextModels, null, 2))
    }
    setSaveNotice(null)
  }, [appId])

  const dirty = useMemo(() => {
    if (!view) return false
    if (tab === 'json') {
      return rawSettingsText !== JSON.stringify(view.settings ?? {}, null, 2) ||
        (appId === 'pi' && rawModelsText !== JSON.stringify(view.models_config ?? { providers: {} }, null, 2))
    }
    return isDraftDirty(view, { settings: draftSettings, models_config: draftModels })
  }, [view, tab, rawSettingsText, rawModelsText, appId, draftSettings, draftModels])

  const hasParseErrors = Boolean(view?.parse_errors?.settings || view?.parse_errors?.models_config)

  const handleRevert = () => {
    if (!view) return
    applyView(view)
    setSaveNotice(null)
  }

  const handleSave = async () => {
    if (!api || saving) return
    let settingsToSave = draftSettings
    let modelsToSave = draftModels
    const mode = tab === 'json' ? 'replace' : 'merge'

    if (tab === 'json') {
      const parsedSettings = validateJsonDraft(rawSettingsText, 'Settings JSON')
      if (!parsedSettings.ok) {
        setRawError(parsedSettings.error)
        return
      }
      settingsToSave = parsedSettings.value
      if (appId === 'pi') {
        const parsedModels = validateJsonDraft(rawModelsText || '{}', 'models.json')
        if (!parsedModels.ok) {
          setRawError(parsedModels.error)
          return
        }
        modelsToSave = parsedModels.value
      }
      setRawError(null)
    }

    setSaving(true)
    setSaveNotice(null)
    try {
      const updated = await api.saveHarnessSettings(
        appId,
        buildSavePayload({
          appId,
          settings: settingsToSave,
          modelsConfig: modelsToSave,
          mode,
          forceOverwriteInvalid: forceOverwrite,
        }),
      )
      applyView(updated)
      setSaveNotice({ ok: true, text: 'Saved configuration.' })
      onSaved?.()
    } catch (err) {
      setSaveNotice({ ok: false, text: errorCopy(err) })
    } finally {
      setSaving(false)
    }
  }

  const runAuthAction = async (body, successText) => {
    if (!api || authBusy) return
    setAuthBusy(true)
    setAuthNotice(null)
    try {
      const updated = await api.harnessProviderAuth(appId, body)
      applyView(updated)
      setAuthNotice({ ok: true, text: successText })
      onSaved?.()
    } catch (err) {
      setAuthNotice({ ok: false, text: errorCopy(err) })
    } finally {
      setAuthBusy(false)
    }
  }

  return (
    <section className="dv-as-root" aria-label={`${appName} native settings`}>
      <div className="dv-as-tabs" role="tablist" aria-label={`${appName} settings sections`} hidden={!view && !!loadError}>
        {TABS.map((t) => (
          <button
            key={t.id}
            type="button"
            role="tab"
            aria-label={t.label}
            className="dv-as-tab"
            aria-selected={tab === t.id}
            onClick={() => {
              if (tab === 'json' && t.id !== 'json') {
                const s = validateJsonDraft(rawSettingsText, 'Settings JSON')
                if (s.ok) setDraftSettings(s.value)
                if (appId === 'pi') {
                  const m = validateJsonDraft(rawModelsText || '{}', 'models.json')
                  if (m.ok) setDraftModels(m.value)
                }
              } else if (t.id === 'json') {
                setRawSettingsText(JSON.stringify(draftSettings ?? {}, null, 2))
                if (appId === 'pi') setRawModelsText(JSON.stringify(draftModels ?? { providers: {} }, null, 2))
              }
              setTab(t.id)
            }}
          >
            <span className="dv-as-tab-full">{t.label}</span>
            <span className="dv-as-tab-short">{t.short}</span>
          </button>
        ))}
      </div>

      <div className="dv-as-body">
        {loading && !view ? (
          <div className="dv-as-loading" role="status">Loading {appName} configuration…</div>
        ) : loadError && !view ? (
          <div className="dv-as-load-error" role="alert">
            <strong>Couldn’t load {appName} settings</strong>
            <p>{loadError}</p>
            <button type="button" className="dv-act" onClick={load}>Retry</button>
          </div>
        ) : (
          <>
            {hasParseErrors && (
              <div className="dv-as-banner warn" role="alert">
                <Warning size={16} aria-hidden="true" />
                <div>
                  <strong>Existing config file has invalid JSON</strong>
                  <p>
                    {[view?.parse_errors?.settings, view?.parse_errors?.models_config].filter(Boolean).join(' · ')}
                  </p>
                  <label className="dv-as-checkbox">
                    <input
                      type="checkbox"
                      checked={forceOverwrite}
                      onChange={(e) => setForceOverwrite(e.target.checked)}
                    />
                    <span>Overwrite the invalid file when saving</span>
                  </label>
                </div>
              </div>
            )}

            {tab === 'providers' && (
              <div className="dv-as-stack">
                <DefaultModelSection appId={appId} settings={draftSettings} onPatch={patchSettings} />
                <AppProvidersEditor
                  appId={appId}
                  settings={draftSettings}
                  modelsConfig={draftModels}
                  onChange={replaceBoth}
                />
              </div>
            )}

            {tab === 'behavior' && (
              <div className="dv-as-stack">
                {appId === 'pi' && <PiBehaviorTab settings={draftSettings} onPatch={patchSettings} />}
                {appId === 'opencode' && <OpenCodeBehaviorTab settings={draftSettings} onPatch={patchSettings} />}
                {appId === 'freehand' && <FreehandBehaviorTab settings={draftSettings} onPatch={patchSettings} />}
              </div>
            )}

            {tab === 'auth' && (
              <AuthAccountsTab
                appId={appId}
                appName={appName}
                installed={installed}
                view={view}
                busy={authBusy}
                notice={authNotice}
                onSignIn={onSignIn}
                onAction={runAuthAction}
              />
            )}

            {tab === 'json' && (
              <div className="dv-as-stack">
                <div className="dv-as-subhead">
                  <div>
                    <h4>Raw configuration JSON</h4>
                    <p>
                      Stored keys remain hidden as <code>{REDACTED_SECRET}</code>. Leave them unchanged to preserve existing credentials.
                    </p>
                  </div>
                </div>
                {rawError && <p className="dv-as-error-line" role="alert">{rawError}</p>}
                <label className="dv-as-field">
                  <span className="pv">{view?.primary_path ?? 'settings.json'}</span>
                  <textarea
                    className="dv-as-textarea pv"
                    rows={12}
                    spellCheck={false}
                    value={rawSettingsText}
                    onChange={(e) => {
                      setRawSettingsText(e.target.value)
                      setRawError(null)
                      setSaveNotice(null)
                    }}
                  />
                </label>
                {appId === 'pi' && (
                  <label className="dv-as-field">
                    <span className="pv">{view?.secondary_path ?? 'models.json'}</span>
                    <textarea
                      className="dv-as-textarea pv"
                      rows={10}
                      spellCheck={false}
                      value={rawModelsText}
                      onChange={(e) => {
                        setRawModelsText(e.target.value)
                        setRawError(null)
                        setSaveNotice(null)
                      }}
                    />
                  </label>
                )}
              </div>
            )}
          </>
        )}
      </div>

      <footer className="dv-as-footer" role="region" aria-label="Settings actions" hidden={!view} data-idle={!dirty && !saveNotice || undefined}>
        <div className="dv-as-footer-status" role="status">
          {saveNotice ? (
            <span className={saveNotice.ok ? 'ok' : 'err'}>
              {saveNotice.ok && <Check size={13} aria-hidden="true" />}
              {saveNotice.text}
            </span>
          ) : dirty ? (
            <span className="dirty">Unsaved changes</span>
          ) : view?.primary_path ? (
            <span className="muted pv">{view.primary_path}</span>
          ) : (
            <span className="muted">Ready</span>
          )}
        </div>
        <div className="dv-as-footer-actions">
          <button
            type="button"
            className="dv-act"
            disabled={!dirty || saving || loading}
            onClick={handleRevert}
          >
            Revert
          </button>
          <button
            type="button"
            className="dv-act dv-apps-primary"
            disabled={!dirty || saving || loading}
            onClick={handleSave}
          >
            {saving ? 'Saving…' : 'Save settings'}
          </button>
        </div>
      </footer>
    </section>
  )
}

function DefaultModelSection({ appId, settings, onPatch }) {
  if (appId === 'pi') {
    return (
      <div className="dv-as-section">
        <div className="dv-as-subhead">
          <div>
            <h4>Default model &amp; thinking</h4>
            <p>Applied when starting new Pi Agent sessions on this machine.</p>
          </div>
        </div>
        <div className="dv-as-grid">
          <label className="dv-as-field">
            <span>Default provider</span>
            <input
              type="text"
              className="dv-as-input pv"
              value={settings?.defaultProvider ?? ''}
              placeholder="e.g. openai, anthropic, ollama"
              onChange={(e) => onPatch(['defaultProvider'], e.target.value || undefined)}
            />
          </label>
          <label className="dv-as-field">
            <span>Default model</span>
            <input
              type="text"
              className="dv-as-input pv"
              value={settings?.defaultModel ?? ''}
              dir="ltr" placeholder="e.g. gpt-5 or claude-sonnet-4"
              onChange={(e) => onPatch(['defaultModel'], e.target.value || undefined)}
            />
          </label>
          <label className="dv-as-field">
            <span>Default thinking level</span>
            <AppSelectField
              label="Default thinking level"
              value={settings?.defaultThinkingLevel ?? ''}
              options={[
                { id: '', label: 'App default' },
                ...['off', 'minimal', 'low', 'medium', 'high', 'xhigh'].map((lvl) => ({ id: lvl, label: lvl })),
              ]}
              onChange={(val) => onPatch(['defaultThinkingLevel'], val || undefined)}
            />
          </label>
          <label className="dv-as-field">
            <span>Enabled models allowlist (CSV)</span>
            <input
              type="text"
              className="dv-as-input pv"
              value={Array.isArray(settings?.enabledModels) ? settings.enabledModels.join(', ') : ''}
              placeholder="Leave empty for all"
              onChange={(e) => {
                const items = parseCsvWords(e.target.value)
                onPatch(['enabledModels'], items.length ? items : undefined)
              }}
            />
          </label>
        </div>
      </div>
    )
  }

  if (appId === 'opencode') {
    return (
      <div className="dv-as-section">
        <div className="dv-as-subhead">
          <div>
            <h4>Default models &amp; provider filters</h4>
            <p>Controls OpenCode&apos;s primary model, lightweight summary model, and enabled providers.</p>
          </div>
        </div>
        <div className="dv-as-grid">
          <label className="dv-as-field">
            <span>Primary model (provider/model)</span>
            <input
              type="text"
              className="dv-as-input pv"
              value={settings?.model ?? ''}
              dir="ltr" placeholder="e.g. openai/gpt-5"
              onChange={(e) => onPatch(['model'], e.target.value || undefined)}
            />
          </label>
          <label className="dv-as-field">
            <span>Small model (titles &amp; summaries)</span>
            <input
              type="text"
              className="dv-as-input pv"
              value={settings?.small_model ?? ''}
              dir="ltr" placeholder="e.g. openai/gpt-4o-mini"
              onChange={(e) => onPatch(['small_model'], e.target.value || undefined)}
            />
          </label>
          <label className="dv-as-field">
            <span>Default agent</span>
            <input
              type="text"
              className="dv-as-input pv"
              value={settings?.default_agent ?? ''}
              placeholder="e.g. build"
              onChange={(e) => onPatch(['default_agent'], e.target.value || undefined)}
            />
          </label>
          <label className="dv-as-field">
            <span>Enabled providers (CSV)</span>
            <input
              type="text"
              className="dv-as-input pv"
              value={Array.isArray(settings?.enabled_providers) ? settings.enabled_providers.join(', ') : ''}
              placeholder="Leave empty for all"
              onChange={(e) => {
                const items = parseCsvWords(e.target.value)
                onPatch(['enabled_providers'], items.length ? items : undefined)
              }}
            />
          </label>
          <label className="dv-as-field dv-as-span-2">
            <span>Disabled providers (CSV)</span>
            <input
              type="text"
              className="dv-as-input pv"
              value={Array.isArray(settings?.disabled_providers) ? settings.disabled_providers.join(', ') : ''}
              placeholder="None"
              onChange={(e) => {
                const items = parseCsvWords(e.target.value)
                onPatch(['disabled_providers'], items.length ? items : undefined)
              }}
            />
          </label>
        </div>
      </div>
    )
  }

  return (
    <div className="dv-as-section">
      <div className="dv-as-subhead">
        <div>
          <h4>Default runtime &amp; endpoint</h4>
          <p>Top-level Freehand defaults, or select a saved connection below.</p>
        </div>
      </div>
      <div className="dv-as-grid">
        <label className="dv-as-field">
          <span>Provider</span>
          <input
            type="text"
            className="dv-as-input pv"
            value={settings?.provider ?? ''}
            placeholder="openai or anthropic"
            onChange={(e) => onPatch(['provider'], e.target.value || undefined)}
          />
        </label>
        <label className="dv-as-field">
          <span>Model</span>
          <input
            type="text"
            className="dv-as-input pv"
            value={settings?.model ?? ''}
            dir="ltr" placeholder="e.g. gpt-5"
            onChange={(e) => onPatch(['model'], e.target.value || undefined)}
          />
        </label>
        <label className="dv-as-field">
          <span>Reasoning effort</span>
          <AppSelectField
            label="Reasoning effort"
            value={settings?.reasoning_effort ?? ''}
            options={[
              { id: '', label: 'Default' },
              ...['none', 'low', 'medium', 'high', 'xhigh', 'max'].map((lvl) => ({ id: lvl, label: lvl })),
            ]}
            onChange={(val) => onPatch(['reasoning_effort'], val || undefined)}
          />
        </label>
        <label className="dv-as-field">
          <span>Service tier</span>
          <AppSelectField
            label="Service tier"
            value={settings?.service_tier ?? ''}
            options={[
              { id: '', label: 'Default' },
              ...['default', 'flex', 'priority'].map((tier) => ({ id: tier, label: tier })),
            ]}
            onChange={(val) => onPatch(['service_tier'], val || undefined)}
          />
        </label>
        <label className="dv-as-field">
          <span>Base URL override</span>
          <input
            type="url"
            className="dv-as-input pv"
            value={settings?.api_base ?? ''}
            dir="ltr"
            placeholder="https://api.openai.com/v1"
            onChange={(e) => onPatch(['api_base'], e.target.value || undefined)}
          />
        </label>
        <label className="dv-as-field">
          <span>API key env var</span>
          <input
            type="text"
            className="dv-as-input pv"
            value={settings?.api_key_env ?? ''}
            placeholder="OPENAI_API_KEY"
            onChange={(e) => onPatch(['api_key_env'], e.target.value || undefined)}
          />
        </label>
        <label className="dv-as-field">
          <span>Preferred auth mode</span>
          <AppSelectField
            label="Preferred auth mode"
            value={settings?.auth ?? ''}
            options={[
              { id: '', label: 'Auto' },
              { id: 'chatgpt', label: 'ChatGPT subscription' },
              { id: 'api_key', label: 'API key' },
            ]}
            onChange={(val) => onPatch(['auth'], val || undefined)}
          />
        </label>
        <label className="dv-as-field">
          <span>Model catalog URL</span>
          <input
            type="url"
            className="dv-as-input pv"
            value={settings?.model_catalog_url ?? ''}
            dir="ltr"
            placeholder="Optional custom catalog JSON URL"
            onChange={(e) => onPatch(['model_catalog_url'], e.target.value || undefined)}
          />
        </label>
      </div>
    </div>
  )
}

function PiBehaviorTab({ settings, onPatch }) {
  return (
    <>
      <div className="dv-as-section">
        <div className="dv-as-subhead">
          <div>
            <h4>Auto-compaction &amp; branch summaries</h4>
            <p>Summarize older context automatically before reaching model limits.</p>
          </div>
        </div>
        <div className="dv-as-toggles">
          <label className="dv-as-checkbox">
            <input
              type="checkbox"
              checked={getIn(settings, ['compaction', 'enabled'], true) !== false}
              onChange={(e) => onPatch(['compaction', 'enabled'], e.target.checked)}
            />
            <span>Auto-compact long conversations</span>
          </label>
          <label className="dv-as-checkbox">
            <input
              type="checkbox"
              checked={Boolean(getIn(settings, ['branchSummary', 'skipPrompt'], false))}
              onChange={(e) => onPatch(['branchSummary', 'skipPrompt'], e.target.checked)}
            />
            <span>Skip branch summary confirmation prompt</span>
          </label>
        </div>
        <div className="dv-as-grid">
          <label className="dv-as-field">
            <span>Compaction reserve tokens</span>
            <input
              type="number"
              className="dv-as-input"
              value={getIn(settings, ['compaction', 'reserveTokens'], '')}
              placeholder="16384"
              onChange={(e) => onPatch(['compaction', 'reserveTokens'], e.target.value ? Number(e.target.value) : undefined)}
            />
          </label>
          <label className="dv-as-field">
            <span>Keep recent tokens</span>
            <input
              type="number"
              className="dv-as-input"
              value={getIn(settings, ['compaction', 'keepRecentTokens'], '')}
              placeholder="20000"
              onChange={(e) => onPatch(['compaction', 'keepRecentTokens'], e.target.value ? Number(e.target.value) : undefined)}
            />
          </label>
          <label className="dv-as-field">
            <span>Branch summary reserve tokens</span>
            <input
              type="number"
              className="dv-as-input"
              value={getIn(settings, ['branchSummary', 'reserveTokens'], '')}
              placeholder="16384"
              onChange={(e) => onPatch(['branchSummary', 'reserveTokens'], e.target.value ? Number(e.target.value) : undefined)}
            />
          </label>
          <label className="dv-as-field">
            <span>Hide thinking block</span>
            <AppSelectField
              label="Hide thinking block"
              value={settings?.hideThinkingBlock ? 'yes' : 'no'}
              options={[
                { id: 'no', label: 'Show thinking block' },
                { id: 'yes', label: 'Hide thinking block' },
              ]}
              onChange={(val) => onPatch(['hideThinkingBlock'], val === 'yes')}
            />
          </label>
        </div>
      </div>

      <div className="dv-as-section">
        <div className="dv-as-subhead">
          <div>
            <h4>Thinking token budgets</h4>
            <p>Token limits for reasoning models across each thinking tier.</p>
          </div>
        </div>
        <div className="dv-as-grid dv-as-grid-4">
          {['minimal', 'low', 'medium', 'high'].map((tier) => (
            <label className="dv-as-field" key={tier}>
              <span>{tier}</span>
              <input
                type="number"
                className="dv-as-input"
                value={getIn(settings, ['thinkingBudgets', tier], '')}
                placeholder="Default"
                onChange={(e) => onPatch(['thinkingBudgets', tier], e.target.value ? Number(e.target.value) : undefined)}
              />
            </label>
          ))}
        </div>
      </div>

      <div className="dv-as-section">
        <div className="dv-as-subhead">
          <div>
            <h4>Steering, transport &amp; retries</h4>
          </div>
        </div>
        <div className="dv-as-grid">
          <label className="dv-as-field">
            <span>Steering mode</span>
            <AppSelectField
              label="Steering mode"
              value={settings?.steeringMode ?? 'one-at-a-time'}
              options={[
                { id: 'one-at-a-time', label: 'One at a time' },
                { id: 'all', label: 'Deliver all queued messages' },
              ]}
              onChange={(val) => onPatch(['steeringMode'], val)}
            />
          </label>
          <label className="dv-as-field">
            <span>Follow-up mode</span>
            <AppSelectField
              label="Follow-up mode"
              value={settings?.followUpMode ?? 'one-at-a-time'}
              options={[
                { id: 'one-at-a-time', label: 'One at a time' },
                { id: 'all', label: 'Deliver all follow-ups' },
              ]}
              onChange={(val) => onPatch(['followUpMode'], val)}
            />
          </label>
          <label className="dv-as-field">
            <span>Transport</span>
            <AppSelectField
              label="Transport"
              value={settings?.transport ?? 'sse'}
              options={[
                { id: 'sse', label: 'SSE' },
                { id: 'websocket', label: 'WebSocket' },
                { id: 'auto', label: 'Auto' },
              ]}
              onChange={(val) => onPatch(['transport'], val)}
            />
          </label>
          <label className="dv-as-field">
            <span>Retry max attempts</span>
            <input
              type="number"
              className="dv-as-input"
              value={getIn(settings, ['retry', 'maxRetries'], '')}
              placeholder="3"
              onChange={(e) => onPatch(['retry', 'maxRetries'], e.target.value ? Number(e.target.value) : undefined)}
            />
          </label>
          <label className="dv-as-field">
            <span>Retry base delay (ms)</span>
            <input
              type="number"
              className="dv-as-input"
              value={getIn(settings, ['retry', 'baseDelayMs'], '')}
              placeholder="2000"
              onChange={(e) => onPatch(['retry', 'baseDelayMs'], e.target.value ? Number(e.target.value) : undefined)}
            />
          </label>
          <label className="dv-as-field">
            <span>Retry max delay (ms)</span>
            <input
              type="number"
              className="dv-as-input"
              value={getIn(settings, ['retry', 'maxDelayMs'], '')}
              placeholder="60000"
              onChange={(e) => onPatch(['retry', 'maxDelayMs'], e.target.value ? Number(e.target.value) : undefined)}
            />
          </label>
        </div>
        <div className="dv-as-toggles">
          <label className="dv-as-checkbox">
            <input
              type="checkbox"
              checked={getIn(settings, ['retry', 'enabled'], true) !== false}
              onChange={(e) => onPatch(['retry', 'enabled'], e.target.checked)}
            />
            <span>Automatic transient error retries</span>
          </label>
          <label className="dv-as-checkbox">
            <input
              type="checkbox"
              checked={Boolean(settings?.quietStartup)}
              onChange={(e) => onPatch(['quietStartup'], e.target.checked)}
            />
            <span>Quiet startup</span>
          </label>
          <label className="dv-as-checkbox">
            <input
              type="checkbox"
              checked={settings?.enableSkillCommands !== false}
              onChange={(e) => onPatch(['enableSkillCommands'], e.target.checked)}
            />
            <span>Enable skill slash commands</span>
          </label>
        </div>
      </div>

      <div className="dv-as-section">
        <div className="dv-as-subhead">
          <div>
            <h4>Shell &amp; local packages / paths</h4>
          </div>
        </div>
        <div className="dv-as-grid">
          <label className="dv-as-field">
            <span>Shell path</span>
            <input
              type="text"
              className="dv-as-input pv"
              value={settings?.shellPath ?? ''}
              dir="ltr" placeholder="Default system shell"
              onChange={(e) => onPatch(['shellPath'], e.target.value || undefined)}
            />
          </label>
          <label className="dv-as-field">
            <span>Shell command prefix</span>
            <input
              type="text"
              className="dv-as-input pv"
              value={settings?.shellCommandPrefix ?? ''}
              dir="ltr"
              placeholder="Optional wrapper command"
              onChange={(e) => onPatch(['shellCommandPrefix'], e.target.value || undefined)}
            />
          </label>
          {['packages', 'extensions', 'skills', 'prompts', 'themes'].map((field) => (
            <label className="dv-as-field" key={field}>
              <span>{field} (one path per line)</span>
              <textarea
                className="dv-as-textarea pv"
                rows={3}
                value={formatLineList(settings?.[field])}
                onChange={(e) => {
                  const list = parseLineList(e.target.value)
                  onPatch([field], list.length ? list : undefined)
                }}
              />
            </label>
          ))}
        </div>
      </div>
    </>
  )
}

function OpenCodeBehaviorTab({ settings, onPatch }) {
  return (
    <>
      <div className="dv-as-section">
        <div className="dv-as-subhead">
          <div>
            <h4>Auto-compaction &amp; tool output</h4>
            <p>Manage automatic context compaction and output truncation bounds in opencode.json.</p>
          </div>
        </div>
        <div className="dv-as-toggles">
          <label className="dv-as-checkbox">
            <input
              type="checkbox"
              checked={getIn(settings, ['compaction', 'auto'], true) !== false}
              onChange={(e) => onPatch(['compaction', 'auto'], e.target.checked)}
            />
            <span>Auto-compact context when nearing window limit</span>
          </label>
          <label className="dv-as-checkbox">
            <input
              type="checkbox"
              checked={Boolean(getIn(settings, ['compaction', 'background'], false))}
              onChange={(e) => onPatch(['compaction', 'background'], e.target.checked)}
            />
            <span>Run compaction in background</span>
          </label>
        </div>
        <div className="dv-as-grid">
          <label className="dv-as-field">
            <span>Keep recent tokens</span>
            <input
              type="number"
              className="dv-as-input"
              value={getIn(settings, ['compaction', 'keep', 'tokens'], '')}
              placeholder="20000"
              onChange={(e) => onPatch(['compaction', 'keep', 'tokens'], e.target.value ? Number(e.target.value) : undefined)}
            />
          </label>
          <label className="dv-as-field">
            <span>Compaction buffer tokens</span>
            <input
              type="number"
              className="dv-as-input"
              value={getIn(settings, ['compaction', 'buffer'], '')}
              placeholder="4096"
              onChange={(e) => onPatch(['compaction', 'buffer'], e.target.value ? Number(e.target.value) : undefined)}
            />
          </label>
          <label className="dv-as-field">
            <span>Tool output max lines</span>
            <input
              type="number"
              className="dv-as-input"
              value={getIn(settings, ['tool_output', 'max_lines'], '')}
              placeholder="2000"
              onChange={(e) => onPatch(['tool_output', 'max_lines'], e.target.value ? Number(e.target.value) : undefined)}
            />
          </label>
          <label className="dv-as-field">
            <span>Tool output max bytes</span>
            <input
              type="number"
              className="dv-as-input"
              value={getIn(settings, ['tool_output', 'max_bytes'], '')}
              placeholder="51200"
              onChange={(e) => onPatch(['tool_output', 'max_bytes'], e.target.value ? Number(e.target.value) : undefined)}
            />
          </label>
        </div>
      </div>

      <div className="dv-as-section">
        <div className="dv-as-subhead">
          <div>
            <h4>Tool permissions matrix</h4>
            <p>Set OpenCode default policy per tool category (overridden per chat if requested).</p>
          </div>
        </div>
        <div className="dv-as-perm-grid">
          {OPENCODE_TOOLS.map((tool) => (
            <label className="dv-as-field" key={tool}>
              <span className="pv">{tool}</span>
              <AppSelectField
                label={`${tool} permission`}
                value={typeof getIn(settings, ['permissions', tool], '') === 'string'
                  ? getIn(settings, ['permissions', tool], '')
                  : ''}
                options={[
                  { id: '', label: 'Default' },
                  { id: 'allow', label: 'Allow' },
                  { id: 'ask', label: 'Ask' },
                  { id: 'deny', label: 'Deny' },
                ]}
                onChange={(val) => onPatch(['permissions', tool], val || undefined)}
              />
            </label>
          ))}
        </div>
      </div>

      <div className="dv-as-section">
        <div className="dv-as-subhead">
          <div>
            <h4>Agents, updates &amp; resources</h4>
          </div>
        </div>
        <div className="dv-as-grid">
          <label className="dv-as-field">
            <span>Subagent depth limit</span>
            <input
              type="number"
              className="dv-as-input"
              min={0}
              value={settings?.subagent_depth ?? ''}
              placeholder="Default"
              onChange={(e) => onPatch(['subagent_depth'], e.target.value ? Number(e.target.value) : undefined)}
            />
          </label>
          <label className="dv-as-field">
            <span>Share mode</span>
            <AppSelectField
              label="Share mode"
              value={settings?.share ?? ''}
              options={[
                { id: '', label: 'Default' },
                { id: 'manual', label: 'Manual' },
                { id: 'auto', label: 'Auto' },
                { id: 'disabled', label: 'Disabled' },
              ]}
              onChange={(val) => onPatch(['share'], val || undefined)}
            />
          </label>
          <label className="dv-as-field">
            <span>Snapshots</span>
            <AppSelectField
              label="Snapshots"
              value={settings?.snapshot === false ? 'false' : (settings?.snapshot ?? '')}
              options={[
                { id: '', label: 'Default' },
                { id: 'auto', label: 'Auto' },
                { id: 'manual', label: 'Manual' },
                { id: 'false', label: 'Disabled' },
              ]}
              onChange={(val) => onPatch(['snapshot'], val === 'false' ? false : val || undefined)}
            />
          </label>
          <label className="dv-as-field">
            <span>Log level</span>
            <AppSelectField
              label="Log level"
              value={settings?.logLevel ?? ''}
              options={[
                { id: '', label: 'Default' },
                ...['DEBUG', 'INFO', 'WARN', 'ERROR'].map((lvl) => ({ id: lvl, label: lvl })),
              ]}
              onChange={(val) => onPatch(['logLevel'], val || undefined)}
            />
          </label>
        </div>
        <div className="dv-as-toggles">
          <label className="dv-as-checkbox">
            <input
              type="checkbox"
              checked={settings?.autoupdate !== false}
              onChange={(e) => onPatch(['autoupdate'], e.target.checked)}
            />
            <span>Automatic OpenCode updates</span>
          </label>
          <label className="dv-as-checkbox">
            <input
              type="checkbox"
              checked={Boolean(settings?.websearch)}
              onChange={(e) => onPatch(['websearch'], e.target.checked)}
            />
            <span>Enable built-in web search tool</span>
          </label>
        </div>
        <div className="dv-as-grid">
          {['instructions', 'plugins'].map((field) => (
            <label className="dv-as-field" key={field}>
              <span>{field} (one path or package per line)</span>
              <textarea
                className="dv-as-textarea pv"
                rows={3}
                value={formatLineList(settings?.[field])}
                onChange={(e) => {
                  const list = parseLineList(e.target.value)
                  onPatch([field], list.length ? list : undefined)
                }}
              />
            </label>
          ))}
        </div>
      </div>
    </>
  )
}

function FreehandBehaviorTab({ settings, onPatch }) {
  const compactionRaw = settings?.compaction
  const compactionOn = typeof compactionRaw === 'boolean'
    ? compactionRaw
    : typeof compactionRaw === 'object' && compactionRaw !== null
      ? compactionRaw.enabled !== false
      : true

  return (
    <>
      <div className="dv-as-section">
        <div className="dv-as-subhead">
          <div>
            <h4>Auto-compaction, steering &amp; titles</h4>
            <p>Controls rolling context summaries, mid-turn steering, and session naming in config.json.</p>
          </div>
        </div>
        <div className="dv-as-toggles">
          <label className="dv-as-checkbox">
            <input
              type="checkbox"
              checked={compactionOn}
              onChange={(e) => onPatch(['compaction'], e.target.checked)}
            />
            <span>Enable automatic context compaction</span>
          </label>
          <label className="dv-as-checkbox">
            <input
              type="checkbox"
              checked={settings?.mid_turn_steering !== false}
              onChange={(e) => onPatch(['mid_turn_steering'], e.target.checked)}
            />
            <span>Mid-turn steering</span>
          </label>
          <label className="dv-as-checkbox">
            <input
              type="checkbox"
              checked={settings?.session_titles !== false}
              onChange={(e) => onPatch(['session_titles'], e.target.checked)}
            />
            <span>Automatic session titles</span>
          </label>
          <label className="dv-as-checkbox">
            <input
              type="checkbox"
              checked={Boolean(settings?.unbounded_connection_retries)}
              onChange={(e) => onPatch(['unbounded_connection_retries'], e.target.checked)}
            />
            <span>Unbounded connection retries</span>
          </label>
        </div>
      </div>

      <div className="dv-as-section">
        <div className="dv-as-subhead">
          <div>
            <h4>Timeouts &amp; network retry budgets</h4>
          </div>
        </div>
        <div className="dv-as-grid">
          <label className="dv-as-field">
            <span>Bash timeout (seconds)</span>
            <input
              type="number"
              className="dv-as-input"
              value={settings?.bash_timeout_s ?? ''}
              placeholder="120"
              onChange={(e) => onPatch(['bash_timeout_s'], e.target.value ? Number(e.target.value) : undefined)}
            />
          </label>
          <label className="dv-as-field">
            <span>Request max retries</span>
            <input
              type="number"
              className="dv-as-input"
              value={settings?.request_max_retries ?? ''}
              placeholder="4"
              onChange={(e) => onPatch(['request_max_retries'], e.target.value ? Number(e.target.value) : undefined)}
            />
          </label>
          <label className="dv-as-field">
            <span>Stream max retries</span>
            <input
              type="number"
              className="dv-as-input"
              value={settings?.stream_max_retries ?? ''}
              placeholder="5"
              onChange={(e) => onPatch(['stream_max_retries'], e.target.value ? Number(e.target.value) : undefined)}
            />
          </label>
          <label className="dv-as-field">
            <span>Stream idle timeout (ms)</span>
            <input
              type="number"
              className="dv-as-input"
              value={settings?.stream_idle_timeout_ms ?? ''}
              placeholder="300000"
              onChange={(e) => onPatch(['stream_idle_timeout_ms'], e.target.value ? Number(e.target.value) : undefined)}
            />
          </label>
          <label className="dv-as-field">
            <span>Total retry budget (seconds)</span>
            <input
              type="number"
              className="dv-as-input"
              value={settings?.retry_budget_s ?? ''}
              placeholder="300"
              onChange={(e) => onPatch(['retry_budget_s'], e.target.value ? Number(e.target.value) : undefined)}
            />
          </label>
        </div>
      </div>

      <div className="dv-as-section">
        <div className="dv-as-subhead">
          <div>
            <h4>Shell environment policy</h4>
            <p>Controls which environment variables Freehand passes into tool subprocesses.</p>
          </div>
        </div>
        <div className="dv-as-grid">
          <label className="dv-as-field">
            <span>Inherit mode</span>
            <AppSelectField
              label="Inherit mode"
              value={getIn(settings, ['shell_environment_policy', 'inherit'], '')}
              options={[
                { id: '', label: 'Default' },
                { id: 'all', label: 'All' },
                { id: 'core', label: 'Core only' },
                { id: 'none', label: 'None' },
              ]}
              onChange={(val) => onPatch(['shell_environment_policy', 'inherit'], val || undefined)}
            />
          </label>
          <label className="dv-as-checkbox">
            <input
              type="checkbox"
              checked={Boolean(getIn(settings, ['shell_environment_policy', 'ignore_default_excludes'], false))}
              onChange={(e) => onPatch(['shell_environment_policy', 'ignore_default_excludes'], e.target.checked)}
            />
            <span>Ignore default secret variable excludes</span>
          </label>
          <label className="dv-as-field">
            <span>Exclude patterns (CSV)</span>
            <input
              type="text"
              className="dv-as-input pv"
              value={formatCsv(getIn(settings, ['shell_environment_policy', 'exclude'], []))}
              onChange={(e) => {
                const items = parseCsvWords(e.target.value)
                onPatch(['shell_environment_policy', 'exclude'], items.length ? items : undefined)
              }}
            />
          </label>
          <label className="dv-as-field">
            <span>Include only patterns (CSV)</span>
            <input
              type="text"
              className="dv-as-input pv"
              value={formatCsv(getIn(settings, ['shell_environment_policy', 'include_only'], []))}
              onChange={(e) => {
                const items = parseCsvWords(e.target.value)
                onPatch(['shell_environment_policy', 'include_only'], items.length ? items : undefined)
              }}
            />
          </label>
        </div>
      </div>
    </>
  )
}

function formatCsv(arr) {
  return Array.isArray(arr) ? arr.join(', ') : ''
}

function AuthAccountsTab({ appId, appName, installed, view, busy, notice, onSignIn, onAction }) {
  const auth = view?.auth ?? {}
  const accounts = Array.isArray(auth.accounts) ? auth.accounts : []
  const apiKeys = Array.isArray(auth.api_keys) ? auth.api_keys : []
  const [providerInput, setProviderInput] = useState(appId === 'freehand' ? 'OPENAI_API_KEY' : 'openai')
  const [secretInput, setSecretInput] = useState('')

  const handleSaveKey = async (event) => {
    event.preventDefault()
    if (!providerInput.trim() || !secretInput.trim()) return
    await onAction(
      { action: 'set_api_key', provider: providerInput.trim(), api_key: secretInput.trim() },
      `Saved key for ${providerInput.trim()}.`,
    )
    setSecretInput('')
  }

  return (
    <div className="dv-as-stack">
      <div className="dv-as-section">
        <div className="dv-as-subhead">
          <div>
            <h4>Sign in with ChatGPT</h4>
            <p>
              {auth.chatgpt_signed_in
                ? `${appName} currently has an active ChatGPT OAuth credential.`
                : `Authorize ${appName} with your ChatGPT account.`}
            </p>
          </div>
          <div className="dv-as-card-actions">
            {installed && (
              <button type="button" className="dv-act dv-apps-primary" onClick={onSignIn}>
                <SignIn size={14} aria-hidden="true" />
                {auth.chatgpt_signed_in ? 'Re-authenticate with ChatGPT' : 'Sign in with ChatGPT'}
              </button>
            )}
            {auth.chatgpt_signed_in && appId === 'pi' && (
              <button
                type="button"
                className="dv-act dv-apps-danger"
                disabled={busy}
                onClick={() => onAction({ action: 'sign_out_chatgpt', provider: 'openai' }, 'Signed out of ChatGPT.')}
              >
                <SignOut size={14} aria-hidden="true" />Sign out
              </button>
            )}
          </div>
        </div>

        {auth.probe_error && <p className="dv-as-error-line" role="alert">{auth.probe_error}</p>}
        {notice && (
          <p className={notice.ok ? 'dv-as-ok-line' : 'dv-as-error-line'} role="status">{notice.text}</p>
        )}

        {accounts.length > 0 && (
          <div className="dv-as-cards">
            {accounts.map((acc) => (
              <div className="dv-as-card" key={`${acc.provider}-${acc.id}`}>
                <div className="dv-as-card-head dv-as-static-row">
                  <div>
                    <div className="dv-as-card-title">{acc.label || acc.id}</div>
                    <div className="dv-as-meta">
                      {acc.provider} · {acc.method || 'oauth'}
                      {acc.active ? ' · Active' : ''}
                    </div>
                  </div>
                  <div className="dv-as-card-actions">
                    {!acc.active && (appId === 'opencode' || appId === 'freehand') && (
                      <button
                        type="button"
                        className="dv-as-mini"
                        disabled={busy}
                        onClick={() => onAction(
                          { action: 'switch_credential', provider: acc.provider, credential_id: acc.id },
                          `Switched active ${acc.provider} credential.`,
                        )}
                      >
                        Use account
                      </button>
                    )}
                    <button
                      type="button"
                      className="dv-as-mini danger"
                      disabled={busy}
                      onClick={() => onAction(
                        { action: 'sign_out_chatgpt', provider: acc.provider, credential_id: acc.id },
                        `Removed ${acc.label || acc.id}.`,
                      )}
                    >
                      <SignOut size={12} aria-hidden="true" />Sign out
                    </button>
                  </div>
                </div>
              </div>
            ))}
          </div>
        )}
      </div>

      <div className="dv-as-section">
        <div className="dv-as-subhead">
          <div>
            <h4>Stored API keys (write-only)</h4>
            <p>
              {appId === 'pi'
                ? 'Saved inside ~/.pi/agent/auth.json.'
                : appId === 'opencode'
                  ? 'Saved in opencode.json under providers.<id>.settings.apiKey.'
                  : 'Saved inside ~/.freehand/auth.json under api_keys (by env var name, e.g. OPENAI_API_KEY).'}
            </p>
          </div>
        </div>

        <form className="dv-as-key-form" onSubmit={handleSaveKey}>
          <input
            type="text"
            className="dv-as-input pv"
            value={providerInput}
            onChange={(e) => setProviderInput(e.target.value)}
            placeholder={appId === 'freehand' ? 'OPENAI_API_KEY' : 'Provider id (e.g. openai, anthropic)'}
            aria-label="Provider or environment key name"
          />
          <input
            type="password"
            className="dv-as-input"
            value={secretInput}
            onChange={(e) => setSecretInput(e.target.value)}
            dir="ltr"
            placeholder="Paste API key (write-only)"
            autoComplete="off"
            aria-label="API key value"
          />
          <button type="submit" className="dv-act" disabled={busy || !providerInput.trim() || !secretInput.trim()}>
            <Plus size={14} aria-hidden="true" />Save key
          </button>
        </form>

        {apiKeys.length === 0 ? (
          <div className="dv-as-empty">No stored API keys detected.</div>
        ) : (
          <div className="dv-as-cards">
            {apiKeys.map((item) => (
              <div className="dv-as-card" key={`${item.provider}-${item.name}`}>
                <div className="dv-as-card-head dv-as-static-row">
                  <div className="dv-as-key-meta">
                    <Key size={14} aria-hidden="true" />
                    <span className="dv-as-card-title pv">{item.name}</span>
                    <span className="dv-as-pill saved">Stored (hidden)</span>
                  </div>
                  <button
                    type="button"
                    className="dv-as-mini danger"
                    disabled={busy}
                    onClick={() => onAction(
                      { action: 'remove_api_key', provider: item.provider || item.name },
                      `Removed key for ${item.name}.`,
                    )}
                  >
                    <Trash size={12} aria-hidden="true" />Remove
                  </button>
                </div>
              </div>
            ))}
          </div>
        )}
      </div>
    </div>
  )
}

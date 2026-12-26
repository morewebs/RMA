import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { CaretLeft, Check, Plus, SignIn, Warning } from '@phosphor-icons/react'
import AppProvidersEditor from './AppProvidersEditor.jsx'
import { LinkRow, RowGroup, SettingRow } from './AppSettingRows.jsx'
import { APP_PAGES, pageSummary, pageTitle } from './app-settings-pages.js'
import { buildSavePayload, cloneJson, isDraftDirty, validateJsonDraft } from './app-settings.js'
import { errorCopy } from './error-copy.js'

const jsonText = (value) => JSON.stringify(value, null, 2)
const SAVED_FOR = 2500

/** The App's models, for its rows to choose from. Asked once the page shows. */
function useModelList(load, wanted) {
  const [state, setState] = useState({ list: null, loading: false, failed: false })
  const latest = useRef(load)
  latest.current = load
  useEffect(() => {
    if (!wanted || !latest.current) return undefined
    let gone = false
    setState({ list: null, loading: true, failed: false })
    latest.current().then(
      (list) => { if (!gone) setState({ list: list ?? [], loading: false, failed: false }) },
      () => { if (!gone) setState({ list: null, loading: false, failed: true }) },
    )
    return () => { gone = true }
  }, [wanted])
  return state
}

/**
 * An App's own settings: a short list that says what is set, and a page behind
 * each row that needs one. `page` is the open one, which the window holds so
 * that it can put the rest of the App away. `saveSlot` is where the save bar
 * goes, outside of what scrolls, so that it moves nothing when it appears.
 */
export default function AppSettingsPanel({ api, appId, appName, installed, page, onPage, saveSlot, loadModels, onOpenModels, onSignIn, onSaved, authRevision = 0 }) {
  const [loading, setLoading] = useState(true)
  const [loadError, setLoadError] = useState(null)
  const [view, setView] = useState(null)
  const [settings, setSettings] = useState({})
  const [modelsConfig, setModelsConfig] = useState(null)
  const [rawSettings, setRawSettings] = useState('{}')
  const [rawModels, setRawModels] = useState('')
  const [rawError, setRawError] = useState(null)
  // What was edited as a file is saved as one, so that a line taken out stays out.
  const [wholeFile, setWholeFile] = useState(false)
  const [forceOverwrite, setForceOverwrite] = useState(false)
  const [saving, setSaving] = useState(false)
  const [notice, setNotice] = useState(null)
  const [authBusy, setAuthBusy] = useState(false)
  const [authNotice, setAuthNotice] = useState(null)
  const models = useModelList(loadModels, Boolean(installed && view))
  const backRef = useRef(null)
  const openedFrom = useRef(null)
  const rowRefs = useRef({})

  const applyView = useCallback((data) => {
    setView(data)
    setSettings(cloneJson(data?.settings ?? {}))
    setModelsConfig(data?.models_config ? cloneJson(data.models_config) : null)
    setRawSettings(jsonText(data?.settings ?? {}))
    setRawModels(jsonText(data?.models_config ?? { providers: {} }))
    setRawError(null)
    setWholeFile(false)
    setForceOverwrite(false)
  }, [])

  const load = useCallback(async () => {
    if (!api) return
    setLoading(true)
    setLoadError(null)
    try {
      applyView(await api.harnessSettings(appId))
    } catch (err) {
      setLoadError(errorCopy(err))
    } finally {
      setLoading(false)
    }
  }, [api, appId, applyView])

  useEffect(() => {
    void load()
  }, [load, authRevision])

  useEffect(() => {
    if (!notice?.ok) return undefined
    const timer = setTimeout(() => setNotice(null), SAVED_FOR)
    return () => clearTimeout(timer)
  }, [notice])

  // The keyboard goes along: to Back on a page, and to its row on the way out.
  useEffect(() => {
    if (page) {
      openedFrom.current = page
      backRef.current?.focus({ preventScroll: true })
    } else if (openedFrom.current) {
      const row = rowRefs.current[openedFrom.current]
      openedFrom.current = null
      row?.focus()
    }
  }, [page])

  const change = useCallback((next) => {
    setSettings(next)
    setNotice(null)
  }, [])

  const dirty = useMemo(() => {
    if (!view) return false
    if (page === 'file') {
      return rawSettings !== jsonText(view.settings ?? {}) ||
        (appId === 'pi' && rawModels !== jsonText(view.models_config ?? { providers: {} }))
    }
    return isDraftDirty(view, { settings, models_config: modelsConfig })
  }, [view, page, rawSettings, rawModels, appId, settings, modelsConfig])

  /** The file as it was typed, or null with the reason shown. */
  const readFile = () => {
    const typed = validateJsonDraft(rawSettings, view?.secondary_path ? 'The settings file' : 'The file')
    const typedModels = appId === 'pi' ? validateJsonDraft(rawModels || '{}', 'The models file') : { ok: true, value: modelsConfig }
    const wrong = [typed, typedModels].find((entry) => !entry.ok)
    setRawError(wrong?.error ?? null)
    return wrong ? null : { settings: typed.value, modelsConfig: typedModels.value }
  }

  const open = (id) => {
    if (id === 'file') {
      setRawSettings(jsonText(settings ?? {}))
      setRawModels(jsonText(modelsConfig ?? { providers: {} }))
      setRawError(null)
    }
    onPage(id)
  }

  const goBack = () => {
    if (page === 'file' && dirty) {
      const typed = readFile()
      // What was typed would be lost, so it stays until it is right or reverted.
      if (!typed) return
      setSettings(typed.settings)
      setModelsConfig(typed.modelsConfig)
      setWholeFile(true)
    }
    onPage(null)
  }

  const save = async () => {
    if (!api || saving) return
    const typed = page === 'file' ? readFile() : { settings, modelsConfig }
    if (!typed) return
    setSaving(true)
    setNotice(null)
    try {
      applyView(await api.saveHarnessSettings(appId, buildSavePayload({
        appId,
        ...typed,
        mode: page === 'file' || wholeFile ? 'replace' : 'merge',
        forceOverwriteInvalid: forceOverwrite,
      })))
      setNotice({ ok: true, text: 'Saved' })
      onSaved?.()
    } catch (err) {
      setNotice({ ok: false, text: errorCopy(err) })
    } finally {
      setSaving(false)
    }
  }

  const runAuthAction = async (body, text) => {
    if (!api || authBusy) return
    setAuthBusy(true)
    setAuthNotice(null)
    try {
      applyView(await api.harnessProviderAuth(appId, body))
      setAuthNotice({ ok: true, text })
      onSaved?.()
    } catch (err) {
      setAuthNotice({ ok: false, text: errorCopy(err) })
    } finally {
      setAuthBusy(false)
    }
  }

  if (!view) {
    return loadError ? (
      <div className="dv-as-load-error" role="alert">
        <strong>Couldn’t load {appName} settings</strong>
        <p>{loadError}</p>
        <button type="button" className="dv-act" onClick={load}>Retry</button>
      </div>
    ) : loading ? <div className="dv-as-loading" role="status">Loading settings…</div> : null
  }

  const parseErrors = [view.parse_errors?.settings, view.parse_errors?.models_config].filter(Boolean)
  const drawRows = (groups) => groups.map((group, index) => (
    <RowGroup key={group.title ?? index} title={group.title}>
      {group.rows.map((row) => {
        if (row.kind === 'page') {
          return <LinkRow key={row.id} label={row.label} onOpen={() => open(row.id)}
            value={pageSummary(appId, row.id, { settings, modelsConfig, view })}
            rowRef={(node) => { rowRefs.current[row.id] = node }} />
        }
        if (row.kind === 'server') return installed && onOpenModels ? <LinkRow key="server" label={row.label} onOpen={onOpenModels} /> : null
        return <SettingRow key={row.path.join('.')} row={row} settings={settings} onChange={change} models={models} />
      })}
    </RowGroup>
  ))

  return (
    <section className="as-root" data-page={page || undefined} aria-label={page ? pageTitle(appId, page) : `${appName} settings`}>
      {page && (
        <div className="as-page-head">
          <button type="button" className="dv-apps-icon-button" ref={backRef} onClick={goBack} aria-label={`Back to ${appName}`} title={`Back to ${appName}`}>
            <CaretLeft size={16} aria-hidden="true" />
          </button>
          <h4>{pageTitle(appId, page)}</h4>
          {page === 'keys' && installed && (
            <button type="button" className="dv-act" onClick={onSignIn}>
              <SignIn size={14} aria-hidden="true" />{view.auth?.chatgpt_signed_in ? 'Sign in again with ChatGPT' : 'Sign in with ChatGPT'}
            </button>
          )}
        </div>
      )}

      {/* Keyed, so that each page comes in as one. */}
      <div className="as-body" key={page ?? 'home'} data-from={page ? 'row' : openedFrom.current ? 'page' : undefined}>
        {parseErrors.length > 0 && (
          <div className="dv-as-banner warn" role="alert">
            <Warning size={16} aria-hidden="true" />
            <div>
              <strong>The config file has a mistake in it</strong>
              <p className="pv">{parseErrors.join(' ')}</p>
              <label className="dv-as-checkbox">
                <input type="checkbox" checked={forceOverwrite} onChange={({ target }) => setForceOverwrite(target.checked)} />
                <span>Replace the file when I save</span>
              </label>
            </div>
          </div>
        )}

        {!page && drawRows(APP_PAGES[appId].home)}
        {page === 'providers' && (
          <AppProvidersEditor appId={appId} settings={settings} modelsConfig={modelsConfig}
            onChange={(next) => {
              change(next.settings)
              if (appId === 'pi') setModelsConfig(next.modelsConfig ?? { providers: {} })
            }} />
        )}
        {page && drawRows(APP_PAGES[appId].pages[page] ?? [])}
        {page === 'keys' && <KeysPage appId={appId} view={view} busy={authBusy} notice={authNotice} onAction={runAuthAction} />}
        {page === 'file' && (
          <>
            <p className="as-note">Saved keys stay hidden here. Leave their placeholders as they are to keep them.</p>
            {rawError && <p className="dv-as-error-line" role="alert">{rawError}</p>}
            <FileField path={view.primary_path ?? 'settings.json'} rows={appId === 'pi' ? 12 : 18} value={rawSettings}
              onChange={(text) => { setRawSettings(text); setRawError(null); setNotice(null) }} />
            {appId === 'pi' && (
              <FileField path={view.secondary_path ?? 'models.json'} rows={12} value={rawModels}
                onChange={(text) => { setRawModels(text); setRawError(null); setNotice(null) }} />
            )}
          </>
        )}
      </div>

      {saveSlot && (dirty || notice) && createPortal(
        <div className="as-save" role="region" aria-label="Unsaved settings">
          <span role="status" data-tone={notice ? (notice.ok ? 'ok' : 'error') : undefined}>
            {notice?.ok && <Check size={14} weight="bold" aria-hidden="true" />}
            {notice?.text ?? 'Unsaved changes'}
          </span>
          {dirty && <>
            <button type="button" className="dv-act" disabled={saving} onClick={() => { applyView(view); setNotice(null) }}>Revert</button>
            <button type="button" className="dv-act dv-apps-primary" disabled={saving} onClick={save}>{saving ? 'Saving…' : 'Save'}</button>
          </>}
        </div>,
        saveSlot,
      )}
    </section>
  )
}

function FileField({ path, rows, value, onChange }) {
  return (
    <label className="dv-as-field">
      <span className="pv">{path}</span>
      <textarea className="dv-as-textarea pv" rows={rows} spellCheck={false} value={value} onChange={({ target }) => onChange(target.value)} />
    </label>
  )
}

const KEY_NAME = {
  freehand: { label: 'Variable', first: 'OPENAI_API_KEY' },
  pi: { label: 'Provider', first: 'openai' },
  opencode: { label: 'Provider', first: 'openai' },
}

function KeysPage({ appId, view, busy, notice, onAction }) {
  const auth = view.auth ?? {}
  const accounts = Array.isArray(auth.accounts) ? auth.accounts : []
  const keys = Array.isArray(auth.api_keys) ? auth.api_keys : []
  const naming = KEY_NAME[appId]
  const [name, setName] = useState(naming.first)
  const [secret, setSecret] = useState('')
  const switches = appId === 'opencode' || appId === 'freehand'

  const saveKey = async (event) => {
    event.preventDefault()
    if (!name.trim() || !secret.trim()) return
    await onAction({ action: 'set_api_key', provider: name.trim(), api_key: secret.trim() }, `Saved the key for ${name.trim()}.`)
    setSecret('')
  }

  return (
    <>
      {auth.probe_error && <p className="dv-as-error-line" role="alert">{auth.probe_error}</p>}
      {(accounts.length > 0 || (auth.chatgpt_signed_in && appId === 'pi')) && (
        <RowGroup title="Sign-ins">
          {accounts.map((account) => (
            <div className="as-row" key={`${account.provider}-${account.id}`}>
              <span className="as-label">
                <span className="pv">{account.label || account.id}</span>
                <small>{account.provider}{account.active ? ', in use' : ''}</small>
              </span>
              {!account.active && switches && (
                <button type="button" className="dv-act" disabled={busy} aria-label={`Use ${account.label || account.id}`}
                  onClick={() => onAction({ action: 'switch_credential', provider: account.provider, credential_id: account.id }, `Now using ${account.label || account.id}.`)}>Use</button>
              )}
              <button type="button" className="dv-act" disabled={busy} aria-label={`Sign out ${account.label || account.id}`}
                onClick={() => onAction({ action: 'sign_out_chatgpt', provider: account.provider, credential_id: account.id }, `Signed out ${account.label || account.id}.`)}>Sign out</button>
            </div>
          ))}
          {accounts.length === 0 && (
            <div className="as-row">
              <span className="as-label">ChatGPT</span>
              <button type="button" className="dv-act" disabled={busy}
                onClick={() => onAction({ action: 'sign_out_chatgpt', provider: 'openai' }, 'Signed out of ChatGPT.')}>Sign out</button>
            </div>
          )}
        </RowGroup>
      )}
      <RowGroup title="API keys">
        {keys.map((item) => (
          <div className="as-row" key={`${item.provider}-${item.name}`}>
            <span className="as-label pv">{item.name}</span>
            <button type="button" className="dv-act" disabled={busy} aria-label={`Remove the key for ${item.name}`}
              onClick={() => onAction({ action: 'remove_api_key', provider: item.provider || item.name }, `Removed the key for ${item.name}.`)}>Remove</button>
          </div>
        ))}
        <form className="as-row as-key-form" onSubmit={saveKey}>
          <input type="text" className="dv-as-input pv" value={name} spellCheck={false} aria-label={naming.label} placeholder={naming.label}
            onChange={({ target }) => setName(target.value)} />
          <input type="password" className="dv-as-input" value={secret} autoComplete="off" aria-label="API key" placeholder="Paste a key"
            onChange={({ target }) => setSecret(target.value)} />
          <button type="submit" className="dv-act" disabled={busy || !name.trim() || !secret.trim()}>
            <Plus size={14} aria-hidden="true" />Add key
          </button>
        </form>
      </RowGroup>
      <p className={notice && !notice.ok ? 'dv-as-error-line' : 'as-note'} role="status">{notice?.text}</p>
    </>
  )
}

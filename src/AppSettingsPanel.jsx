import { useCallback, useEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { CaretLeft, Check, Warning } from '@phosphor-icons/react'
import AppProviders from './AppProviders.jsx'
import { LinkRow, RowGroup, SettingRow } from './AppSettingRows.jsx'
import { APP_PAGES } from './app-settings-pages.js'
import { applyIgnoredPermissions, ignoredPermissions } from './app-permissions.js'
import { buildSavePayload, carryChanges, cloneJson, isDraftDirty, validateJsonDraft } from './app-settings.js'
import { errorCopy } from './error-copy.js'

const jsonText = (value) => JSON.stringify(value, null, 2)
const SAVED_FOR = 5000
// A change to one of these can change which models there are.
const PROVIDER_KEYS = ['providers', 'provider', 'connections', 'active_connection', 'enabled_providers', 'disabled_providers']

const draftOf = (view) => ({ settings: cloneJson(view.settings ?? {}), models_config: cloneJson(view.models_config ?? null) })
const carry = (from, to, onto) => ({
  settings: carryChanges(from.settings ?? {}, to.settings ?? {}, onto.settings ?? {}),
  models_config: carryChanges(from.models_config ?? null, to.models_config ?? null, onto.models_config ?? null),
})
const mistakesIn = (view) => [view?.parse_errors?.settings, view?.parse_errors?.models_config].filter(Boolean)
const providersOf = ({ settings, models_config }) => jsonText([PROVIDER_KEYS.map((key) => settings?.[key]), models_config])

/** The App's models, for its rows to choose from. Asked once the page shows, and again when its providers change. */
function useModelList(load, wanted) {
  const [state, setState] = useState({ list: null, loading: false, failed: false })
  const [asked, setAsked] = useState(0)
  const latest = useRef(load)
  latest.current = load
  useEffect(() => {
    if (!wanted || !latest.current) return undefined
    let gone = false
    setState((now) => ({ ...now, loading: true, failed: false }))
    latest.current({ fresh: asked > 0 }).then(
      (list) => { if (!gone) setState({ list: list ?? [], loading: false, failed: false }) },
      () => { if (!gone) setState((now) => ({ ...now, loading: false, failed: true })) },
    )
    return () => { gone = true }
  }, [wanted, asked])
  return [state, useCallback(() => setAsked((n) => n + 1), [])]
}

/**
 * An App's own settings, all on one page. A switch or a choice is saved as it is
 * made, with a way back. What is typed over several fields, a server or the file
 * itself, waits for Save. `page` is 'file' while the file is open, which the
 * window holds so that it can put the rest of the App away. `saveSlot` is where
 * the save bar goes, outside of what scrolls, so that it moves nothing.
 */
export default function AppSettingsPanel({ api, appId, appName, installed, page, onPage, saveSlot, loadModels, onOpenModels, onSignIn, onSaved, authRevision = 0 }) {
  const [loadError, setLoadError] = useState(null)
  const [loading, setLoading] = useState(true)
  // The file as the machine last gave it, and as it is here. The refs are for
  // saves, which finish after more was changed.
  const [view, setView] = useState(null)
  const [draft, setDraft] = useState({ settings: {}, models_config: null })
  const saved = useRef(null)
  const now = useRef(draft)
  const [file, setFile] = useState({ settings: '{}', models: '' })
  const [fileError, setFileError] = useState(null)
  const [waits, setWaits] = useState(false)
  const [forceOverwrite, setForceOverwrite] = useState(false)
  const [saving, setSaving] = useState(false)
  const [notice, setNotice] = useState(null)
  const [authBusy, setAuthBusy] = useState(false)
  // Why a sign-in or a key was refused, shown by the providers.
  const [authNotice, setAuthNotice] = useState(null)
  const [models, reloadModels] = useModelList(loadModels, Boolean(installed && view))
  const queue = useRef(Promise.resolve())
  const backRef = useRef(null)
  const fileRow = useRef(null)
  const wasOpen = useRef(false)

  const keep = useCallback((next) => {
    now.current = next
    setDraft(next)
  }, [])

  /** Takes the machine's answer, with whatever was changed here since `from` on top. */
  const land = useCallback((answer, from) => {
    keep(from ? carry(from, now.current, draftOf(answer)) : draftOf(answer))
    saved.current = answer
    setView(answer)
  }, [keep])

  // One request at a time, so that no answer puts an older file over a newer one.
  const inTurn = useCallback((task) => {
    const done = queue.current.then(task)
    queue.current = done.catch(() => {})
    return done
  }, [])

  const load = useCallback(async () => {
    if (!api) return
    setLoading(true)
    setLoadError(null)
    try {
      await inTurn(async () => land(await api.harnessSettings(appId), saved.current))
    } catch (err) {
      setLoadError(errorCopy(err))
    } finally {
      setLoading(false)
    }
  }, [api, appId, inTurn, land])

  useEffect(() => { void load() }, [load, authRevision])

  useEffect(() => {
    if (!notice?.ok) return undefined
    const timer = setTimeout(() => setNotice(null), SAVED_FOR)
    return () => clearTimeout(timer)
  }, [notice])

  // The keyboard goes along: to Back on the file, and to its row on the way out.
  useEffect(() => {
    if (page) backRef.current?.focus({ preventScroll: true })
    else if (wasOpen.current) fileRow.current?.focus()
    wasOpen.current = Boolean(page)
  }, [page])

  const mistakes = mistakesIn(view)
  const fileTouched = page === 'file' && (file.settings !== jsonText(draft.settings) ||
    (appId === 'pi' && file.models !== jsonText(draft.models_config ?? { providers: {} })))
  const dirty = Boolean(view) && (fileTouched || isDraftDirty(view, draft))
  const asks = dirty && (waits || fileTouched || mistakes.length > 0 || notice?.ok === false)

  const push = ({ force = false, back = true } = {}) => inTurn(async () => {
    const from = saved.current
    const sent = now.current
    if (!isDraftDirty(from, sent) && !force) return
    setSaving(true)
    try {
      // Read again first: the App or an editor may have written to the file.
      const latest = force ? from : await api.harnessSettings(appId)
      if (!force && mistakesIn(latest).length) {
        land(latest, from)
        return
      }
      const next = force ? sent : carry(from, sent, latest)
      const answer = await api.saveHarnessSettings(appId, buildSavePayload({
        appId, settings: next.settings, modelsConfig: next.models_config, mode: 'replace', forceOverwriteInvalid: force,
      }))
      land(answer, sent)
      setWaits(false)
      setForceOverwrite(false)
      setNotice({ ok: true, text: 'Saved', undo: back ? draftOf(from) : null })
      if (providersOf(from) !== providersOf(sent)) {
        reloadModels()
        onSaved?.()
      }
    } catch (err) {
      setNotice({ ok: false, text: errorCopy(err) })
    } finally {
      setSaving(false)
    }
  })

  const patch = ({ settings, modelsConfig }) => ({ settings, models_config: modelsConfig === undefined ? now.current.models_config : modelsConfig })
  /** One press: saved at once, unless something else on the page waits for Save. */
  const change = (next) => {
    keep(patch(next))
    if (!waits && !mistakes.length) void push()
  }
  const edit = (next) => {
    keep(patch(next))
    setWaits(true)
    setNotice(null)
  }
  const undo = () => {
    keep(notice.undo)
    void push({ back: false })
  }

  /** The file as it was typed, or null with the reason shown. */
  const readFile = () => {
    const typed = validateJsonDraft(file.settings, view.secondary_path ? 'The settings file' : 'The file')
    const typedModels = appId === 'pi' ? validateJsonDraft(file.models || '{}', 'The models file') : { ok: true, value: draft.models_config }
    const wrong = [typed, typedModels].find((entry) => !entry.ok)
    setFileError(wrong?.error ?? null)
    return wrong ? null : { settings: typed.value, models_config: typedModels.value }
  }
  const showFile = (from) => {
    setFile({ settings: jsonText(from.settings ?? {}), models: jsonText(from.models_config ?? { providers: {} }) })
    setFileError(null)
  }
  const openFile = () => {
    showFile(now.current)
    onPage('file')
  }
  const goBack = () => {
    if (fileTouched) {
      const typed = readFile()
      // What was typed would be lost, so it stays until it is right or reverted.
      if (!typed) return
      keep(typed)
      setWaits(true)
    }
    onPage(null)
  }

  const save = async () => {
    if (saving) return
    if (page === 'file') {
      const typed = readFile()
      if (!typed) return
      keep(typed)
    }
    await push({ force: mistakes.length > 0 && forceOverwrite, back: false })
    if (page === 'file') showFile(now.current)
  }
  const revert = () => {
    const back = draftOf(view)
    keep(back)
    showFile(back)
    setWaits(false)
    setNotice(null)
  }

  const auth = async (body, text) => {
    setAuthBusy(true)
    setAuthNotice(null)
    try {
      await inTurn(async () => {
        const from = saved.current
        land(await api.harnessProviderAuth(appId, body), from)
      })
      setNotice({ ok: true, text })
      reloadModels()
      onSaved?.()
      return true
    } catch (err) {
      setAuthNotice(errorCopy(err))
      return false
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

  const ignored = appId === 'opencode' ? ignoredPermissions(draft.settings) : 0
  const fileName = String(view.primary_path ?? '').split(/[\\/]/).pop()

  return (
    <section className="as-root" data-page={page || undefined} aria-label={page ? 'Config file' : `${appName} settings`}>
      {page && (
        <div className="as-page-head">
          <button type="button" className="dv-apps-icon-button" ref={backRef} onClick={goBack} aria-label={`Back to ${appName}`} title={`Back to ${appName}`}>
            <CaretLeft size={16} aria-hidden="true" />
          </button>
          <h4>Config file</h4>
        </div>
      )}

      {/* Keyed, so that each page comes in as one. */}
      <div className="as-body" key={page ?? 'home'} data-from={page ? 'row' : wasOpen.current ? 'page' : undefined}>
        {mistakes.length > 0 && (
          <div className="dv-as-banner warn" role="alert">
            <Warning size={16} aria-hidden="true" />
            <div>
              <strong>The config file has a mistake in it</strong>
              <p className="pv">{mistakes.join(' ')}</p>
              <label className="dv-as-checkbox">
                <input type="checkbox" checked={forceOverwrite} onChange={({ target }) => setForceOverwrite(target.checked)} />
                <span>Replace the file when I save</span>
              </label>
            </div>
          </div>
        )}

        {!page && APP_PAGES[appId].map((group) => (group.kind === 'providers' ? (
          <AppProviders key="providers" appId={appId} appName={appName} settings={draft.settings} modelsConfig={draft.models_config} view={view}
            busy={authBusy} notice={authNotice} onDismiss={() => setAuthNotice(null)} onChange={change} onEdit={edit} onAuth={auth} onOpenFile={openFile}
            onSignIn={installed ? onSignIn : null} onFindServer={installed ? onOpenModels : null} />
        ) : (
          <RowGroup key={group.title} title={group.title} note={group.note}>
            {group.title === 'Permissions' && ignored > 0 && (
              <div className="as-row" role="status">
                <span className="as-label">{ignored === 1 ? 'A permission' : `${ignored} permissions`} saved earlier never took effect
                  <small>OpenCode skips the form RMA saved {ignored === 1 ? 'it' : 'them'} in.</small></span>
                <button type="button" className="dv-act" onClick={() => change({ settings: applyIgnoredPermissions(draft.settings) })}>Use {ignored === 1 ? 'it' : 'them'} now</button>
              </div>
            )}
            {group.rows.map((row) => (row.kind === 'file'
              ? <LinkRow key="file" label={row.label} value={fileName} onOpen={openFile} rowRef={fileRow} />
              : <SettingRow key={row.label} appId={appId} row={row} settings={draft.settings} models={models} onChange={(settings) => change({ settings })} />))}
          </RowGroup>
        )))}
        {page === 'file' && (
          <>
            <p className="as-note">Saved keys stay hidden here. Leave their placeholders as they are to keep them.</p>
            {fileError && <p className="dv-as-error-line" role="alert">{fileError}</p>}
            <FileField path={view.primary_path ?? 'settings.json'} rows={appId === 'pi' ? 12 : 18} value={file.settings}
              onChange={(settings) => { setFile((old) => ({ ...old, settings })); setFileError(null); setNotice(null) }} />
            {appId === 'pi' && (
              <FileField path={view.secondary_path ?? 'models.json'} rows={12} value={file.models}
                onChange={(text) => { setFile((old) => ({ ...old, models: text })); setFileError(null); setNotice(null) }} />
            )}
          </>
        )}
      </div>

      {saveSlot && (asks || notice) && createPortal(
        <div className="as-save" data-brief={!asks || undefined} role="region" aria-label="Changes to settings">
          <span role="status" data-tone={notice ? (notice.ok ? 'ok' : 'error') : undefined}>
            {notice?.ok && <Check size={14} weight="bold" aria-hidden="true" />}
            {notice?.text ?? 'Unsaved changes'}
          </span>
          {asks ? <>
            <button type="button" className="dv-act" disabled={saving} onClick={revert}>Revert</button>
            <button type="button" className="dv-act dv-apps-primary" disabled={saving || (mistakes.length > 0 && !forceOverwrite)} onClick={save}>{saving ? 'Saving…' : 'Save'}</button>
          </> : notice?.undo && <button type="button" className="dv-act" onClick={undo}>Undo</button>}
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

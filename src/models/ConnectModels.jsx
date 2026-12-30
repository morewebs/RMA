// Add models: sign in to ChatGPT, or give a server's address. One screen and
// one press. The server is checked and added by the same button, and only
// something that went wrong asks for anything more.
//
// What happens is said in a room kept for it under the button, so nothing the
// person is looking at moves.

import { useCallback, useEffect, useId, useRef, useState } from 'react'
import { ArrowClockwise, CaretDown, CaretLeft, CaretRight, HardDrives, X } from '@phosphor-icons/react'
import { usePhoneLayout } from '../phone-layout.js'
import { useBack } from '../use-back.js'
import { useDialog } from '../dialog-focus.js'
import { errorCopy } from '../error-copy.js'
import { newRequestId } from '../api/daemon.js'
import { hasTauri, isMobile } from '../platform.js'
import { ModelMark } from '../model-marks.jsx'
import PickerMenu from '../PickerMenu.jsx'
import SignInModal from '../SignInModal.jsx'
import { CHATGPT_PLAN, accountSupport, codexSignInChoices, createNamedAppAccount } from '../app-accounts.js'
import { useAnchoredPicker } from '../use-anchored-picker.js'
import { isChatGpt, localServersLeft, planAccountName, shortAddress, unfinishedPlanAccount } from './connections.js'
import { addressProblem, checkOutcome, followCheck, freeName, stepAnnouncement, suggestedName } from './connect-flow.js'
import './models.css'

const AUTH_KINDS = [
  { id: 'auto', name: 'Auto' },
  { id: 'bearer', name: 'Bearer token' },
  { id: 'api_key', name: 'x-api-key header' },
  { id: 'none', name: 'No key' },
]

/**
 * Whether ChatGPT can be signed in to here, and why not. `harnesses` is the
 * machine's App list, null while it loads; `here` is this computer's own app.
 */
export function chatGptHere(harnesses, { here, web = false }) {
  const codex = harnesses?.find((entry) => entry.id === 'codex')
  const available = Boolean(hasTauri && !isMobile && !web && here && codexSignInChoices(codex?.sign_in_methods, {
    browserHere: true, named: false, newAccount: true, allowNamedAccounts: accountSupport(codex).supported,
  }).includes(CHATGPT_PLAN))
  return {
    available,
    reason: !harnesses && hasTauri ? 'RMA has not read its App list yet.'
      : harnesses && codex?.available !== true ? 'Install Codex first. RMA signs in to ChatGPT through it.'
      : hasTauri ? 'Update Codex to sign in with a ChatGPT plan.'
        : 'Sign in from the RMA desktop app on this computer.',
  }
}

/**
 * `voice` leaves out ChatGPT, which has no voice models, and so does
 * `serverOnly`, for a press that asked for a server. With `signInAtOnce`
 * the ChatGPT sign-in starts by itself: the press that opened this asked for it.
 * `onSaved(connection)` runs once something was added.
 */
export default function ConnectModels({
  api,
  deviceId = null,
  machineName = null,
  voice = false,
  serverOnly = false,
  signInAtOnce = false,
  connections = null,
  chatgpt = { available: false, reason: null },
  web = false,
  refreshConnections,
  onSaved,
  onClose,
}) {
  const screen = usePhoneLayout()
  const titleId = useId()
  const noteId = useId()
  const panelRef = useRef(null)
  const addressRef = useRef(null)
  const keyRef = useRef(null)
  const submitRef = useRef(null)
  const run = useRef(null)
  // The check outlives the render that started it, and the chat behind may move on.
  const savedRef = useRef(onSaved)
  useEffect(() => { savedRef.current = onSaved })
  // One save, one { id, name }: repeating a lost one must not add a second.
  const saveRequest = useRef(null)
  const alive = useRef(true)
  const menus = useAnchoredPicker('connect')

  const [detected, setDetected] = useState({ status: 'looking', servers: [] })
  const [address, setAddress] = useState('')
  const [apiKey, setApiKey] = useState('')
  const [authKind, setAuthKind] = useState('auto')
  // The server being added: null, or { address, step, checkId, answer, model, error }.
  const [attempt, setAttempt] = useState(null)
  const [busy, setBusy] = useState(null)
  const [fieldError, setFieldError] = useState(null)
  const [planNote, setPlanNote] = useState(null)
  const [signIn, setSignIn] = useState(null)
  const [closeHint, setCloseHint] = useState(false)

  useEffect(() => {
    alive.current = true
    return () => {
      alive.current = false
      run.current?.abort()
    }
  }, [])

  const close = () => { if (busy !== 'save' && busy !== 'plan') onClose() }
  const softClose = () => {
    // A pasted key is not worth losing to a stray click.
    if (apiKey && !closeHint) setCloseHint(true)
    else close()
  }
  useBack(!signIn, softClose)
  useDialog(panelRef, softClose, { open: !signIn })

  // ---- what is already running on this computer ----

  const look = useCallback(async () => {
    setDetected({ status: 'looking', servers: [] })
    try {
      const found = await api.detectConnections()
      if (alive.current) setDetected({ status: 'done', servers: Array.isArray(found?.servers) ? found.servers : [] })
    } catch (err) {
      if (alive.current) setDetected({ status: 'failed', servers: [], message: errorCopy(err) })
    }
  }, [api])
  useEffect(() => { void look() }, [look])

  const known = new Set((connections ?? []).map((entry) => shortAddress(entry.base_url)))
  const servers = detected.servers.filter((entry) => !known.has(shortAddress(entry.base_url)))

  const localLeft = localServersLeft(connections)

  // ---- a server ----

  const save = async ({ checkId, answer, typed }, useAnyway = false) => {
    setBusy('save')
    setAttempt((now) => ({ ...now, error: null }))
    saveRequest.current ??= { id: newRequestId(), name: freeName(suggestedName(answer?.draft, typed), connections) }
    try {
      const saved = await api.saveConnection({
        checkId,
        name: saveRequest.current.name,
        useAnyway,
        requestId: saveRequest.current.id,
      })
      if (alive.current) savedRef.current(saved)
    } catch (err) {
      if (!alive.current) return
      // An answer means this request is settled; only a lost one is repeated.
      const lost = !(err?.status > 0)
      if (!lost) saveRequest.current = null
      setAttempt((now) => ({ ...now, error: errorCopy(err), unsaved: lost ? { checkId, answer, typed, useAnyway } : null }))
      setBusy(null)
    }
  }

  const add = async (typed, { key = null, kind = null, model = null } = {}) => {
    run.current?.abort()
    const mine = new AbortController()
    run.current = mine
    saveRequest.current = null
    setFieldError(null)
    setCloseHint(false)
    setBusy('check')
    setAttempt({ typed, model, answer: null })
    try {
      const started = await api.startConnectionCheck({ address: typed, key, authKind: kind, model })
      if (mine.signal.aborted) return
      if (!started?.check_id) throw new Error('The check did not start.')
      const checkId = started.check_id
      const answer = await followCheck(
        () => api.connectionCheck(checkId, { signal: mine.signal }),
        (beat) => setAttempt((now) => ({ ...now, checkId, answer: beat })),
        { signal: mine.signal },
      )
      if (!answer) return
      if (checkOutcome(answer)?.ok) await save({ checkId, answer, typed })
      else setBusy(null)
    } catch (err) {
      if (mine.signal.aborted) return
      setAttempt((now) => ({ ...now, error: errorCopy(err) }))
      setBusy(null)
    }
  }

  const stop = () => {
    run.current?.abort()
    setBusy(null)
    setAttempt(null)
    addressRef.current?.focus()
  }

  // A check speaks for the address and key it was given, and no others.
  const edited = () => {
    setAttempt(null)
    setCloseHint(false)
    saveRequest.current = null
  }
  const submit = () => {
    if (busy) return
    if (attempt?.unsaved && saveRequest.current) void save(attempt.unsaved, attempt.unsaved.useAnyway)
    else addTyped()
  }

  const addTyped = (model = null) => {
    const problem = address.trim() ? addressProblem(address) : 'Enter the server address.'
    if (problem) {
      setFieldError(problem)
      addressRef.current?.focus()
      return
    }
    void add(address.trim(), {
      key: authKind === 'none' ? null : apiKey.trim() || null,
      kind: authKind === 'auto' ? null : authKind,
      model,
    })
  }
  const addFound = (server) => {
    // It is typed in too, so a key it turns out to need has somewhere to go.
    setAddress(server.base_url)
    void add(server.base_url)
  }

  const working = busy === 'check' || busy === 'save'
  const outcome = working ? null : checkOutcome(attempt?.answer, { name: 'This server', model: attempt?.model })
  const failure = attempt?.error ? { title: attempt.error, detail: null, action: 'retry' } : outcome?.failure ?? null
  const chatModels = (attempt?.answer?.draft?.models ?? [])
    .filter((entry) => (entry.type ?? 'chat') === 'chat')
    .map((entry) => ({ id: entry.id, name: entry.name || entry.id }))

  // A refused key is put right in its own field.
  const wrongKey = failure?.action === 'key'
  useEffect(() => {
    if (wrongKey) keyRef.current?.focus()
  }, [wrongKey, attempt])

  // ---- ChatGPT ----

  const beginPlan = async () => {
    if (busy) return
    setBusy('plan')
    setPlanNote(null)
    try {
      const reply = await api.appAccounts('codex')
      const accounts = Array.isArray(reply?.accounts) ? reply.accounts : []
      const account = unfinishedPlanAccount(accounts, connections)
        ?? await createNamedAppAccount(api, 'codex', planAccountName(accounts))
      if (alive.current) setSignIn(account)
    } catch (err) {
      if (alive.current) setPlanNote({ error: true, text: errorCopy(err) })
    } finally {
      if (alive.current) setBusy(null)
    }
  }
  const atOnce = useRef(null)
  atOnce.current = signInAtOnce && chatgpt.available ? beginPlan : null
  useEffect(() => {
    let cancelled = false
    Promise.resolve().then(() => { if (!cancelled) atOnce.current?.() })
    return () => { cancelled = true }
  }, [])

  const finishPlan = async () => {
    const account = signIn
    const before = new Set((connections ?? []).map((entry) => entry.id))
    setSignIn(null)
    setBusy('plan')
    try {
      const list = await refreshConnections(deviceId)
      const added = list.find((entry) => entry.id === account.id)
        ?? list.find((entry) => isChatGpt(entry) && !before.has(entry.id))
      if (!alive.current) return
      if (added) savedRef.current(added)
      else setPlanNote({ text: 'Not signed in yet.' })
    } catch (err) {
      if (alive.current) setPlanNote({ error: true, text: errorCopy(err) })
    } finally {
      if (alive.current) setBusy(null)
    }
  }

  const title = voice ? 'Add a voice server' : serverOnly ? 'Add your own server' : 'Add models'
  return (
    <>
      <div className="dv-modal-backdrop dv-hm-stack" onMouseDown={(event) => {
        if (event.target === event.currentTarget) softClose()
      }}>
        <div className="dv-modal dv-modal--form mdl-connect" ref={panelRef} tabIndex={-1} role="dialog" aria-modal="true" aria-labelledby={titleId}>
          <div className="dv-modal-head">
            {screen && <button type="button" className="dv-modal-close screen-back" aria-label="Back" onClick={close}><CaretLeft /></button>}
            <h2 className="dv-modal-title" id={titleId}>{title}</h2>
            {!screen && <button type="button" className="dv-modal-close" aria-label="Close" onClick={close}><X size={14} weight="bold" /></button>}
          </div>

          <div className="mdl-connect-body">
            {!voice && !serverOnly && (
              <section className="mdl-add-plan" aria-label="ChatGPT plan">
                <ModelMark maker="openai" size={22} />
                <p>
                  <strong>ChatGPT plan</strong>
                  {/* One place for both, so a note never moves the form below. */}
                  <span className={planNote?.error ? 'mdl-plan-say mdl-line-error' : 'mdl-plan-say'} role={planNote?.error ? 'alert' : 'status'}>
                    {planNote?.text ?? (chatgpt.available ? "For Codex. Use counts as RMA in ChatGPT, against your plan's normal limits." : chatgpt.reason)}
                  </span>
                </p>
                <button type="button" className="dv-act" disabled={!chatgpt.available || working} aria-disabled={busy === 'plan' || undefined} onClick={beginPlan}>
                  {busy === 'plan' ? 'One moment…' : 'Sign in'}
                </button>
              </section>
            )}

            <form className="mdl-add-server" noValidate onSubmit={(event) => { event.preventDefault(); submit() }}>
              {!voice && !serverOnly && <h3>Your own server</h3>}
              <label className="dv-host">
                Address
                <input
                  ref={addressRef}
                  data-dialog-initial
                  value={address}
                  onChange={(event) => { setAddress(event.target.value); setFieldError(null); edited() }}
                  placeholder="localhost:4000"
                  inputMode="url"
                  autoCapitalize="none"
                  autoComplete="off"
                  spellCheck={false}
                  readOnly={working}
                  aria-invalid={Boolean(fieldError) || undefined}
                  aria-describedby={noteId}
                />
              </label>
              <label className="dv-host">
                Key, if it needs one
                <input
                  ref={keyRef}
                  type="password"
                  value={apiKey}
                  onChange={(event) => { setApiKey(event.target.value); edited() }}
                  readOnly={working}
                  disabled={authKind === 'none'}
                  autoComplete="new-password"
                  spellCheck={false}
                  aria-invalid={wrongKey || undefined}
                />
              </label>
              <details className="dv-install-more">
                <summary><CaretRight size={12} aria-hidden="true" />Advanced</summary>
                <div className="dv-host">
                  <span aria-hidden="true">How the key is sent</span>
                  <button type="button" className="dv-select" aria-label={`How the key is sent: ${AUTH_KINDS.find((kind) => kind.id === authKind).name}`} {...menus.trigger('auth')}>
                    {AUTH_KINDS.find((kind) => kind.id === authKind).name}
                    <CaretDown size={12} aria-hidden="true" />
                  </button>
                </div>
                {menus.isOpen('auth') && (
                  <PickerMenu
                    label="How the key is sent"
                    hideSearch
                    items={AUTH_KINDS}
                    selectedId={authKind}
                    onChoose={(id) => { if (!working && id !== authKind) { setAuthKind(id); edited() } menus.close() }}
                    {...menus.menu}
                    align="left"
                  />
                )}
              </details>

              <div className="mdl-add-go">
                <button type="submit" ref={submitRef} className="dv-act dv-apps-primary" aria-disabled={Boolean(busy) || undefined}>
                  {failure && !fieldError ? 'Try again' : 'Add'}
                </button>
                {busy === 'check' && <button type="button" className="dv-act" onClick={stop}>Stop</button>}
                {failure && !attempt.error && outcome?.save && (
                  <button type="button" className="dv-act" onClick={() => { submitRef.current?.focus(); void save(attempt, outcome.useAnyway) }}>Add anyway</button>
                )}
                {failure?.action === 'model' && chatModels.length > 1 && (
                  <button type="button" className="dv-act" {...menus.trigger('model')}>
                    Try another model<CaretDown size={12} aria-hidden="true" />
                  </button>
                )}
                {menus.isOpen('model') && (
                  <PickerMenu
                    label="Model"
                    searchPlaceholder="Search models"
                    items={chatModels}
                    selectedId={attempt?.model}
                    onChoose={(id) => { menus.close(); submitRef.current?.focus(); addTyped(id) }}
                    {...menus.menu}
                  />
                )}
              </div>
              <div className="mdl-add-status" id={noteId}>
                {closeHint ? (
                  <p role="status">Not added yet. Close again to discard the key.</p>
                ) : fieldError || failure ? (
                  <p role="alert" data-tone="error">
                    <strong>{fieldError ?? failure.title}</strong>
                    {!fieldError && failure.detail && <span>{failure.detail}</span>}
                  </p>
                ) : working ? (
                  <p role="status">
                    <ArrowClockwise size={14} className="dv-spin" aria-hidden="true" />
                    {busy === 'save' ? 'Adding…' : stepAnnouncement(attempt?.answer) || 'Reaching the server…'}
                  </p>
                ) : (
                  <p role="status">
                    {`Adding sends up to two short test messages.${apiKey ? ' The key stays on this computer.' : ''}`}
                  </p>
                )}
              </div>
            </form>

            {/* Last, so a server found late never pushes the fields above it. */}
            <section className="mdl-found" aria-label="Found on this computer">
              {servers.map((server) => (
                <div className="mdl-found-row" key={server.base_url}>
                  <HardDrives size={20} aria-hidden="true" />
                  <p>
                    <strong>{server.name}</strong>
                    <span>Running on this computer{Number.isFinite(server.model_count) ? ` with ${server.model_count} ${server.model_count === 1 ? 'model' : 'models'}` : ''}</span>
                  </p>
                  <button type="button" className="dv-act" aria-label={`Add ${server.name}`} aria-disabled={Boolean(busy) || undefined} onClick={() => { if (!busy) addFound(server) }}>Add</button>
                </div>
              ))}
              {servers.length === 0 && (
                <p className="mdl-quiet" role="status">
                  {detected.status === 'looking' ? 'Looking for Ollama and LM Studio…'
                    : detected.status === 'failed' ? detected.message
                      : !localLeft.length ? 'Ollama and LM Studio here are already added.'
                        : `Using ${localLeft.join(' or ')}? Start it and `}
                  {(detected.status === 'failed' || (detected.status === 'done' && localLeft.length > 0)) && (
                    <button type="button" className="mdl-text-button" onClick={look}>look again</button>
                  )}
                </p>
              )}
            </section>
          </div>
        </div>
      </div>

      {signIn && (
        <SignInModal
          harnessId="codex"
          deviceId={deviceId}
          machineName={machineName}
          accountId={signIn.id}
          accountLabel={signIn.label}
          authKind={CHATGPT_PLAN}
          newAccount
          signInMethods={[CHATGPT_PLAN]}
          web={web}
          onDone={finishPlan}
        />
      )}
    </>
  )
}

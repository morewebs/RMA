// Connect a model source: choose where from, then watch five checks.
//
// The panel keeps one height through every step, the five rows are always
// there, and the outcome has its own room under them. Nothing the person is
// looking at moves while the check runs.

import { useCallback, useEffect, useId, useRef, useState } from 'react'
import { ArrowClockwise, CaretDown, CaretLeft, CaretRight, Check, HardDrives, Minus, X } from '@phosphor-icons/react'
import { usePhoneLayout } from '../phone-layout.js'
import { useBack } from '../use-back.js'
import { useDialog } from '../dialog-focus.js'
import { errorCopy } from '../error-copy.js'
import { newRequestId } from '../api/daemon.js'
import { HarnessMark } from '../brand-marks.jsx'
import { ModelMark } from '../model-marks.jsx'
import PickerMenu from '../PickerMenu.jsx'
import SignInModal from '../SignInModal.jsx'
import { ChatGPTUsageLink } from '../AppAccounts.jsx'
import { CHATGPT_PLAN, createNamedAppAccount } from '../app-accounts.js'
import { useAnchoredPicker } from '../use-anchored-picker.js'
import {
  ACTION_WORDS,
  appRows,
  isChatGpt,
  planAccountName,
  shortAddress,
  unfinishedPlanAccount,
  voiceOnly,
} from './connections.js'
import {
  addressProblem,
  checkOutcome,
  followCheck,
  stepAnnouncement,
  stepRows,
  suggestedName,
  testedModel,
} from './connect-flow.js'

const AUTH_KINDS = [
  { id: 'auto', name: 'Work it out' },
  { id: 'bearer', name: 'Bearer token' },
  { id: 'api_key', name: 'x-api-key header' },
  { id: 'none', name: 'No key' },
]

/**
 * `connection` tests a saved one again instead of adding one, right away with
 * `startAtOnce`. `chatgpt` is { available, reason }.
 * `view` is the step it opens on. For a `voice` server that is its address:
 * there is nothing to choose before it.
 * `onSaved(connection)` runs after a new connection is stored, `onTested()`
 * after a saved one was checked. `canDetect` is false away from this computer.
 */
export default function ConnectModels({
  api,
  deviceId = null,
  machineName = null,
  connection = null,
  startAtOnce = false,
  view: firstView = 'choose',
  voice = false,
  connections = null,
  apps = null,
  chatgpt,
  canDetect = true,
  web = false,
  refreshConnections,
  onSaved,
  onTested,
  onClose,
}) {
  const screen = usePhoneLayout()
  const titleId = useId()
  const problemId = useId()
  const panelRef = useRef(null)
  const titleRef = useRef(null)
  const addressRef = useRef(null)
  const keyRef = useRef(null)
  const primaryRef = useRef(null)
  const checkRun = useRef(null)
  // One save, one id: pressing again after a lost answer must not add a second.
  const saveRequest = useRef(null)
  const alive = useRef(true)
  const menus = useAnchoredPicker('connect')

  const [view, setView] = useState(connection ? 'retest' : voice ? 'server' : firstView)
  const [detected, setDetected] = useState({ status: canDetect ? 'looking' : 'off', servers: [] })
  const [address, setAddress] = useState('')
  const [apiKey, setApiKey] = useState('')
  const [authKind, setAuthKind] = useState('auto')
  const [typedModel, setTypedModel] = useState('')
  const [showProblem, setShowProblem] = useState(false)
  const [model, setModel] = useState(() => testedModel(connection)?.id ?? null)
  const [answer, setAnswer] = useState(null)
  const [checkError, setCheckError] = useState(null)
  const [checkId, setCheckId] = useState(null)
  const [name, setName] = useState('')
  const [saving, setSaving] = useState(null)
  const [saveError, setSaveError] = useState(null)
  const [planBusy, setPlanBusy] = useState(false)
  const [planNote, setPlanNote] = useState(null)
  const [signIn, setSignIn] = useState(null)
  const [closeHint, setCloseHint] = useState(false)

  useEffect(() => {
    alive.current = true
    return () => {
      alive.current = false
      checkRun.current?.abort()
    }
  }, [])

  const problem = addressProblem(address)
  const outcome = checkOutcome(answer, { name: connection?.name ?? suggestedName(answer?.draft, address), model })
  const checking = view === 'check' && !outcome && !checkError
  // Closing here would lose something the person typed or waited for.
  const unsaved = !connection && (view === 'server' ? Boolean(apiKey) : view === 'check' && Boolean(outcome?.save))

  const close = () => { if (!saving && !planBusy) onClose() }
  const softClose = () => {
    if (unsaved && !closeHint) setCloseHint(true)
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
  useEffect(() => {
    if (canDetect && !connection && !voice) void look()
  }, [canDetect, connection, look, voice])

  const known = new Set((connections ?? []).map((entry) => shortAddress(entry.base_url)))
  const servers = detected.servers.filter((entry) => !known.has(shortAddress(entry.base_url)))

  // ---- moving between steps ----

  // The control that was pressed is gone after a step changes, so the
  // keyboard goes to the first thing the new step asks for.
  const [arrival, setArrival] = useState(null)
  useEffect(() => {
    if (arrival) (arrival.focus?.current ?? titleRef.current)?.focus({ preventScroll: true })
  }, [arrival])
  const go = (next, focus = null) => {
    setView(next)
    setCloseHint(false)
    setPlanNote(null)
    setArrival({ focus })
  }

  const openServer = (server = null) => {
    if (server) setAddress(server.base_url)
    setShowProblem(false)
    // A found server needs no typing, so Enter starts the check right away.
    go('server', server ? primaryRef : addressRef)
  }

  const runCheck = async ({ model: chosen = null } = {}) => {
    checkRun.current?.abort()
    const run = new AbortController()
    checkRun.current = run
    saveRequest.current = null
    setModel(chosen)
    setAnswer(null)
    setCheckId(null)
    setCheckError(null)
    setSaveError(null)
    go('check')
    try {
      const started = await api.startConnectionCheck(connection
        ? { connectionId: connection.id, model: chosen }
        : {
            address: address.trim(),
            key: authKind === 'none' ? null : apiKey.trim() || null,
            authKind: authKind === 'auto' ? null : authKind,
            model: chosen,
          })
      if (run.signal.aborted) return
      if (!started?.check_id) throw new Error('The check did not start.')
      setCheckId(started.check_id)
      const last = await followCheck(() => api.connectionCheck(started.check_id, { signal: run.signal }), setAnswer, { signal: run.signal })
      if (!last) return
      if (!connection) setName((typed) => typed || suggestedName(last.draft, address))
      else onTested?.()
    } catch (err) {
      if (!run.signal.aborted) setCheckError(errorCopy(err))
    }
  }

  // The outcome brings its own button. The keyboard moves there only when it is
  // still where the check left it.
  const settled = view === 'check' && !checking
  useEffect(() => {
    if (settled && document.activeElement === titleRef.current) primaryRef.current?.focus({ preventScroll: true })
  }, [settled])

  // After a new key the test is what the button promised, so it starts itself.
  const autoCheck = useRef(null)
  autoCheck.current = startAtOnce ? () => runCheck({ model }) : null
  useEffect(() => {
    let cancelled = false
    Promise.resolve().then(() => { if (!cancelled) autoCheck.current?.() })
    return () => { cancelled = true }
  }, [])

  const submitServer = (event) => {
    event.preventDefault()
    if (!address.trim() || problem) {
      setShowProblem(true)
      addressRef.current?.focus()
      return
    }
    void runCheck({ model: typedModel.trim() || null })
  }

  const save = async (useAnyway = false) => {
    if (saving || !checkId) return
    setSaving(useAnyway ? 'anyway' : 'save')
    setSaveError(null)
    saveRequest.current ??= newRequestId()
    try {
      const saved = await api.saveConnection({
        checkId,
        name: name.trim() || suggestedName(answer?.draft, address),
        useAnyway,
        requestId: saveRequest.current,
      })
      if (alive.current) onSaved(saved)
    } catch (err) {
      if (!alive.current) return
      // An answer means this request is settled; only a lost one is repeated.
      if (err?.status > 0) saveRequest.current = null
      setSaveError(errorCopy(err))
      setSaving(null)
    }
  }

  // ---- ChatGPT ----

  const beginPlan = async () => {
    if (planBusy) return
    setPlanBusy(true)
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
      if (alive.current) setPlanBusy(false)
    }
  }

  const finishPlan = async () => {
    const account = signIn
    const before = new Set((connections ?? []).map((entry) => entry.id))
    setSignIn(null)
    setPlanBusy(true)
    try {
      const list = await refreshConnections(deviceId)
      const added = list.find((entry) => entry.id === account.id)
        ?? list.find((entry) => isChatGpt(entry) && !before.has(entry.id))
      if (!alive.current) return
      if (added) onSaved(added)
      else setPlanNote({ text: 'ChatGPT is not connected yet. You can continue whenever you are ready.' })
    } catch (err) {
      if (alive.current) setPlanNote({ error: true, text: errorCopy(err) })
    } finally {
      if (alive.current) setPlanBusy(false)
    }
  }

  // ---- what is on screen ----

  const back = connection
    ? view === 'check' && !checking ? () => go('retest') : null
    : view === 'check' ? () => {
        checkRun.current?.abort()
        go('server', addressRef)
      }
      : view === 'choose' || voice ? null : () => go('choose')
  const title = connection
    ? `Test ${connection.name}`
    : { choose: 'Connect models', server: voice ? 'Connect a voice server' : 'Connect a server', chatgpt: 'Connect ChatGPT', check: checking ? 'Connecting' : outcome?.ok ? 'Ready to add' : 'Not connected yet' }[view]
  const chatModels = (answer?.draft?.models ?? connection?.models ?? []).filter((entry) => (entry.type ?? 'chat') === 'chat')
  const modelItems = chatModels.map((entry) => ({ id: entry.id, name: entry.name || entry.id }))
  const pickedModel = modelItems.find((entry) => entry.id === model) ?? modelItems[0] ?? null

  const recover = () => {
    if (outcome.failure.action === 'key') {
      if (connection) onTested?.('key')
      else go('server', keyRef)
    } else if (outcome.failure.action === 'signin') onTested?.('signin')
    else void runCheck({ model })
  }
  // Another model is chosen in a menu, so that action is the menu's own button.
  const recoverByModel = outcome?.failure?.action === 'model' && modelItems.length > 1

  return (
    <>
      <div className="dv-modal-backdrop dv-hm-stack" onMouseDown={(event) => {
        if (event.target === event.currentTarget) softClose()
      }}>
        <div className="dv-modal dv-modal--form mdl-connect" ref={panelRef} tabIndex={-1} role="dialog" aria-modal="true" aria-labelledby={titleId}>
          <div className="dv-modal-head">
            {screen && <button type="button" className="dv-modal-close screen-back" aria-label="Back" onClick={back ?? close} disabled={Boolean(saving)}><CaretLeft /></button>}
            <h2 className="dv-modal-title" id={titleId} ref={titleRef} tabIndex={-1}>{title}</h2>
            {!screen && <button type="button" className="dv-modal-close" aria-label="Close" onClick={close} disabled={Boolean(saving)}><X size={14} weight="bold" /></button>}
          </div>

          {view === 'choose' && (
            <div className="mdl-connect-body">
              <div className="mdl-options">
                <button type="button" className="mdl-option" disabled={!chatgpt.available} data-dialog-initial={chatgpt.available || undefined} onClick={() => go('chatgpt', primaryRef)}>
                  <ModelMark maker="openai" size={22} />
                  <span><strong>ChatGPT plan</strong><small>{chatgpt.available ? 'Use the plan you pay for in Codex.' : chatgpt.reason}</small></span>
                  <CaretRight size={14} aria-hidden="true" />
                </button>
                <button type="button" className="mdl-option" data-dialog-initial={!chatgpt.available || undefined} onClick={() => openServer()}>
                  <HardDrives size={22} aria-hidden="true" />
                  <span><strong>Your own server</strong><small>Any address that speaks the OpenAI or Anthropic format.</small></span>
                  <CaretRight size={14} aria-hidden="true" />
                </button>
              </div>
              {/* Last, so a server found late never pushes the choices above it. */}
              {canDetect && (
                <section className="mdl-found" aria-label="Found on this computer">
                  <div className="mdl-block-head">
                    <h3>On this computer</h3>
                    <button type="button" className="mdl-text-button" onClick={look} disabled={detected.status === 'looking'}>Look again</button>
                  </div>
                  <p className="mdl-quiet" role="status">
                    {detected.status === 'looking' ? 'Looking for Ollama and LM Studio…'
                      : detected.status === 'failed' ? detected.message
                        : servers.length ? `${servers.length} found`
                          : detected.servers.length ? 'Everything found here is already connected.'
                            : 'Nothing found. Start Ollama or LM Studio, then look again.'}
                  </p>
                  {servers.length > 0 && (
                    <div className="mdl-options">
                      {servers.map((server) => (
                        <button type="button" className="mdl-option" key={server.base_url} onClick={() => openServer(server)}>
                          <HardDrives size={22} aria-hidden="true" />
                          <span>
                            <strong>{server.name}</strong>
                            <small>{shortAddress(server.base_url)}{Number.isFinite(server.model_count) ? ` · ${server.model_count} ${server.model_count === 1 ? 'model' : 'models'}` : ''}</small>
                          </span>
                          <CaretRight size={14} aria-hidden="true" />
                        </button>
                      ))}
                    </div>
                  )}
                </section>
              )}
            </div>
          )}

          {view === 'server' && (
            <form className="mdl-connect-form" onSubmit={submitServer} noValidate>
              <div className="mdl-connect-body">
                <label className="dv-host">
                  Address
                  <input
                    ref={addressRef}
                    value={address}
                    onChange={(event) => { setAddress(event.target.value); setShowProblem(false) }}
                    onBlur={() => setShowProblem(Boolean(address.trim()))}
                    placeholder="localhost:4000"
                    inputMode="url"
                    autoCapitalize="none"
                    autoComplete="off"
                    spellCheck={false}
                    aria-invalid={showProblem && (Boolean(problem) || !address.trim()) || undefined}
                    aria-describedby={problemId}
                  />
                </label>
                <p className="mdl-field-note" id={problemId} data-tone={showProblem && (problem || !address.trim()) ? 'error' : undefined} role={showProblem && (problem || !address.trim()) ? 'alert' : undefined}>
                  {showProblem ? problem ?? (address.trim() ? 'RMA works out the rest.' : 'Enter the server address.') : 'RMA works out the rest.'}
                </p>
                <label className="dv-host">
                  Key, if it needs one
                  <input
                    ref={keyRef}
                    type="password"
                    value={apiKey}
                    onChange={(event) => setApiKey(event.target.value)}
                    disabled={authKind === 'none'}
                    autoComplete="new-password"
                    spellCheck={false}
                  />
                </label>
                <p className="mdl-field-note">RMA keeps it on this computer and never shows it again.</p>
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
                      onChoose={(id) => { setAuthKind(id); menus.close() }}
                      {...menus.menu}
                      align="left"
                    />
                  )}
                  <label className="dv-host">
                    Model to test
                    <input value={typedModel} onChange={(event) => setTypedModel(event.target.value)} placeholder="The first chat model listed" autoComplete="off" autoCapitalize="none" spellCheck={false} />
                  </label>
                </details>
              </div>
              <Footer hint={closeHint ? 'Not saved yet. Close again to discard the key.' : 'Sends up to two short test messages, which may cost a little.'} back={!screen && back}>
                <button type="submit" className="dv-act dv-apps-primary" ref={primaryRef}>Connect and test</button>
              </Footer>
            </form>
          )}

          {view === 'chatgpt' && (
            <>
              <div className="mdl-connect-body">
                <div className="mdl-disclosure">
                  <p>Sign in once in your browser, then pick its models in Codex. Other Apps can&apos;t use ChatGPT yet.</p>
                  <p>Use counts as RMA in ChatGPT, against your plan&apos;s normal limits.</p>
                  <ChatGPTUsageLink className="mdl-link" />
                </div>
                <p className={planNote?.error ? 'mdl-line-error' : 'mdl-quiet'} role={planNote?.error ? 'alert' : 'status'}>{planNote?.text}</p>
              </div>
              <Footer back={!screen && back} backDisabled={planBusy}>
                <button type="button" className="dv-act dv-apps-primary" ref={primaryRef} onClick={beginPlan} aria-disabled={planBusy || undefined}>
                  {planBusy ? 'One moment…' : 'Continue to ChatGPT'}
                </button>
              </Footer>
            </>
          )}

          {view === 'retest' && (
            <>
              <div className="mdl-connect-body">
                <p className="dv-modal-hint">RMA checks the connection, then asks one model for a short reply and a tool call.</p>
                {pickedModel ? (
                  <div className="dv-host">
                    <span aria-hidden="true">Model to test</span>
                    <button type="button" className="dv-select" aria-label={`Model to test: ${pickedModel.name}`} {...menus.trigger('retest-model')}>
                      {pickedModel.name}
                      <CaretDown size={12} aria-hidden="true" />
                    </button>
                  </div>
                ) : <p className="mdl-quiet">No chat model is known yet. RMA looks for them first.</p>}
                {menus.isOpen('retest-model') && (
                  <PickerMenu
                    label="Model"
                    searchPlaceholder="Search models"
                    items={modelItems}
                    selectedId={pickedModel?.id}
                    onChoose={(id) => { setModel(id); menus.close() }}
                    {...menus.menu}
                    align="left"
                  />
                )}
              </div>
              <Footer hint="Sends up to two short test messages, which may cost a little.">
                <button type="button" className="dv-act dv-apps-primary" ref={primaryRef} data-dialog-initial onClick={() => runCheck({ model: pickedModel?.id ?? null })}>Test</button>
              </Footer>
            </>
          )}

          {view === 'check' && (
            <>
              <div className="mdl-connect-body">
                <p className="mdl-quiet pv">{connection ? shortAddress(connection.base_url) || connection.account_label : shortAddress(answer?.draft?.base_url ?? address)}</p>
                <Steps answer={answer} stopped={Boolean(checkError)} />
                <span className="mdl-sr" role="status">{checkError ? '' : stepAnnouncement(answer)}</span>

                <div className="mdl-outcome">
                  {checkError && <p className="mdl-line-error" role="alert">{checkError}</p>}
                  {outcome?.failure && (
                    <div role="alert">
                      <strong>{outcome.failure.title}</strong>
                      {outcome.failure.detail && <p>{outcome.failure.detail}</p>}
                    </div>
                  )}
                  {/* A failed one can be kept too, and its suggested name may be taken. */}
                  {outcome?.save && !connection && (
                    <label className="dv-host">
                      Name
                      <input value={name} onChange={(event) => setName(event.target.value)} disabled={Boolean(saving)} autoComplete="off" spellCheck={false} />
                    </label>
                  )}
                  {outcome?.ok && <Results draft={answer.draft} apps={apps} />}
                  {saveError && <p className="mdl-line-error" role="alert">{saveError}</p>}
                </div>
              </div>

              <Footer
                hint={closeHint && unsaved ? 'Not saved yet. Close again to discard it.'
                  : outcome?.save === 'later' && !connection ? 'Saved for later, it stays out of model lists until it passes.' : null}
                back={!screen && back}
                backLabel={checking ? 'Stop' : 'Back'}
                backDisabled={Boolean(saving)}
              >
                {checkError && <button type="button" className="dv-act dv-apps-primary" ref={primaryRef} onClick={() => runCheck({ model })}>Try again</button>}
                {outcome && !outcome.ok && (
                  <>
                    {!connection && outcome.save && (
                      <button type="button" className="dv-act" onClick={() => save(false)} aria-disabled={Boolean(saving) || undefined}>{saving === 'save' ? 'Saving…' : 'Save for later'}</button>
                    )}
                    {!connection && outcome.useAnyway && (
                      <button type="button" className="dv-act" onClick={() => save(true)} aria-disabled={Boolean(saving) || undefined}>{saving === 'anyway' ? 'Saving…' : 'Use anyway'}</button>
                    )}
                    {recoverByModel ? (
                      <button type="button" className="dv-act dv-apps-primary" ref={primaryRef} disabled={Boolean(saving)} {...menus.trigger('failed-model')}>
                        Try another model<CaretDown size={12} aria-hidden="true" />
                      </button>
                    ) : (
                      <button type="button" className="dv-act dv-apps-primary" ref={primaryRef} disabled={Boolean(saving)} onClick={recover}>
                        {outcome.failure.action === 'model' ? 'Try again' : outcome.failure.action === 'key' && !connection ? 'Change key' : ACTION_WORDS[outcome.failure.action]}
                      </button>
                    )}
                  </>
                )}
                {outcome?.ok && (connection
                  ? <button type="button" className="dv-act dv-apps-primary" ref={primaryRef} onClick={close}>Done</button>
                  : <button type="button" className="dv-act dv-apps-primary" ref={primaryRef} onClick={() => save(false)} aria-disabled={Boolean(saving) || undefined}>{saving ? 'Saving…' : 'Add'}</button>
                )}
              </Footer>
              {menus.isOpen('failed-model') && (
                <PickerMenu
                  label="Model"
                  searchPlaceholder="Search models"
                  items={modelItems}
                  selectedId={pickedModel?.id}
                  place="above"
                  onChoose={(id) => {
                    menus.close()
                    void runCheck({ model: id })
                  }}
                  {...menus.menu}
                />
              )}
            </>
          )}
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
          allowNamedAccounts
          signInMethods={[CHATGPT_PLAN]}
          web={web}
          onDone={finishPlan}
        />
      )}
    </>
  )
}

function Footer({ hint = null, back = null, backLabel = 'Back', backDisabled = false, children }) {
  return (
    <footer className="mdl-connect-foot">
      <p className="mdl-quiet" role="status">{hint}</p>
      <div>
        {back && <button type="button" className="dv-act mdl-foot-back" onClick={back} disabled={backDisabled}>{backLabel}</button>}
        {children}
      </div>
    </footer>
  )
}

const STEP_WORDS = { pending: 'waiting', running: 'in progress', ok: 'done', failed: 'failed', skipped: 'skipped' }

function Steps({ answer, stopped }) {
  return (
    <ol className="mdl-steps" aria-label="Connection checks">
      {stepRows(answer).map((step) => {
        // With no answer yet the first check is already on its way.
        const state = stopped && step.state === 'running' ? 'pending' : !answer && !stopped && step.id === 'reach' ? 'running' : step.state
        return (
          <li key={step.id} data-state={state}>
            <span className="mdl-step-mark" aria-hidden="true">
              {state === 'ok' ? <Check size={13} weight="bold" />
                : state === 'failed' ? <X size={13} weight="bold" />
                  : state === 'running' ? <ArrowClockwise size={14} className="dv-spin" />
                    : state === 'skipped' ? <Minus size={13} /> : null}
            </span>
            <span>{step.label}<span className="mdl-sr">, {STEP_WORDS[state]}</span></span>
            {step.note && <small>{step.note}</small>}
          </li>
        )
      })}
    </ol>
  )
}

/** Each App by name: ready, ready through RMA, or why it is not. */
function Results({ draft, apps }) {
  const onlyVoice = voiceOnly(draft)
  const rows = onlyVoice ? [] : appRows(draft, { apps })
  const voice = (draft.models ?? []).some((model) => model.type && model.type !== 'chat')
  return (
    <>
      {rows.length > 0 && (
        <ul className="mdl-results" aria-label="Where it works">
          {rows.map((row) => (
            <li key={row.id}>
              <HarnessMark harness={row.id} size={16} />
              <span>{row.name}</span>
              <small data-tone={row.tone}>{row.text}</small>
            </li>
          ))}
        </ul>
      )}
      {voice && <p className="mdl-quiet">{onlyVoice ? 'Its models are for voice.' : 'It has voice models too.'} Once it is added, choose them in Settings &gt; Voice.</p>}
    </>
  )
}

// The Models page of one machine. It answers, in this order: what new chats in
// each App run on, what the person added, and what plugins listen and speak
// with. Everything about one plan or server is behind its name. Settings gives
// the voice rows a page of their own; the Apps window shows both.

import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { CaretDown, CaretRight, HardDrives, Plus, Warning } from '@phosphor-icons/react'
import { useConsole } from '../state/console.jsx'
import { errorCopy } from '../error-copy.js'
import { isMobile } from '../platform.js'
import SignInModal from '../SignInModal.jsx'
import PickerMenu from '../PickerMenu.jsx'
import { useAnchoredPicker } from '../use-anchored-picker.js'
import { CHATGPT_PLAN } from '../app-accounts.js'
import { harnessLabel } from '../harness-names.js'
import { HarnessMark } from '../brand-marks.jsx'
import { ModelMark } from '../model-marks.jsx'
import ConnectionPage from './ConnectionPage.jsx'
import ConnectionEditor from './ConnectionEditor.jsx'
import ConnectModels, { chatGptHere } from './ConnectModels.jsx'
import VoiceDefaults from './VoiceDefaults.jsx'
import {
  connectionDetail, connectionStatus, isChatGpt, modelTestResult, modelsToCome, needsChatGptDisclosure, openingModel, startingApp,
} from './connections.js'
import { failedStep, followCheck, stepAnnouncement } from './connect-flow.js'
import { connectionsProblem } from './connections-cache.js'
import { APP_SOURCE, startChange, startRows } from './model-sections.js'
import './models.css'

const ASK_AGAIN_MS = 1500
const MOST_ASKS = 8

/**
 * `harnesses` is the machine's own App list, or null while it loads or when
 * it could not be read, which `appsError` says. With
 * `connectAtOnce` the add dialog opens over the page, once: `onConnectSeen`
 * tells the window not to ask again. `onConnected` hears about each one added.
 * `openAt` is the connection whose page is shown first. `voice` scrolls to the
 * voice rows and adds voice servers. `part` draws one of the two alone:
 * 'models' or 'voice'. `onUseModel` starts a chat. `back` is the page that opened
 * `openAt`, { label, onBack }, to return to instead of the list here.
 */
export default function ModelsManager({
  deviceId = null,
  machineName = null,
  harnesses = null,
  appsError = null,
  onRetryApps = null,
  web = false,
  connectAtOnce = false,
  onConnectSeen = null,
  onConnected = null,
  openAt = null,
  voice = false,
  part = null,
  onUseModel = null,
  back = null,
}) {
  const {
    apiFor,
    connectionsState,
    refreshConnections,
    applyConnection,
    plugins,
  } = useConsole()
  const api = useMemo(() => apiFor(deviceId), [apiFor, deviceId])
  const { connections, chatgptSharing, error: loadError } = connectionsState(deviceId)
  const [loading, setLoading] = useState(true)
  const [open, setOpen] = useState(openAt)
  const [pending, setPending] = useState(null)
  // The test of a whole connection: { id, text, done }.
  const [testing, setTesting] = useState(null)
  // The tests of single models: { [connection id]: { [model id]: { state, text, detail } } }.
  const [modelTests, setModelTests] = useState({})
  // { id, text }: what went wrong belongs to one connection.
  const [problem, setProblem] = useState(null)
  const [declined, setDeclined] = useState([])
  const [dialog, setDialog] = useState(null)
  const [said, setSaid] = useState('')
  // Dialogs open beside the window's own panel, inside its layer.
  const [host, setHost] = useState(null)
  const place = useCallback((node) => {
    if (node) setHost(node.closest('.dv-modal-backdrop') ?? document.body)
  }, [])
  const pageRef = useRef(null)
  const oneRef = useRef(null)
  const voiceRef = useRef(null)
  const addedRef = useRef(null)
  const alive = useRef(true)
  // One test runs at a time; the rest wait here in the order they were asked for.
  const testQueue = useRef([])
  const testRun = useRef(null)
  useEffect(() => {
    alive.current = true
    return () => {
      alive.current = false
      testQueue.current = []
      testRun.current?.abort()
    }
  }, [])

  // This computer, in the desktop app: the only place a key may be typed or a
  // ChatGPT sign-in may run. Another machine's daemon refuses both.
  const here = deviceId == null && !web && !isMobile
  const apps = useMemo(() => harnesses?.map((entry) => ({
    id: entry.id,
    name: harnessLabel(entry),
    installed: entry.available === true,
  })) ?? null, [harnesses])

  const reload = useCallback(async () => {
    setLoading(true)
    try {
      return await refreshConnections(deviceId)
    } catch {
      // The console keeps the failure beside the list, and it is drawn below.
      return null
    } finally {
      if (alive.current) setLoading(false)
    }
  }, [deviceId, refreshConnections])
  useEffect(() => { void reload() }, [reload])

  // A plan's models, and those of a server from an older RMA, are listed after
  // the first answer. Another machine does not say when, so it is asked again
  // for a while.
  const waiting = (connections ?? []).some(modelsToCome)
  const asks = useRef(0)
  useEffect(() => {
    if (!waiting) {
      asks.current = 0
      return undefined
    }
    if (asks.current >= MOST_ASKS) return undefined
    const timer = setTimeout(() => {
      asks.current += 1
      refreshConnections(deviceId).catch(() => {})
    }, ASK_AGAIN_MS)
    return () => clearTimeout(timer)
  }, [waiting, connections, deviceId, refreshConnections])

  const autoConnect = useRef(connectAtOnce && here)
  useEffect(() => {
    if (!autoConnect.current || !host) return
    autoConnect.current = false
    setDialog({ kind: 'add', voice })
  }, [host, voice])
  useEffect(() => {
    if (connectAtOnce) onConnectSeen?.()
  }, [connectAtOnce, onConnectSeen])

  const ready = connections !== null
  useEffect(() => {
    if (voice && !part && ready) voiceRef.current?.scrollIntoView({ block: 'start' })
  }, [voice, part, ready])

  const chatgpt = chatGptHere(harnesses, { here, web })
  const one = connections?.find((entry) => entry.id === open) ?? null

  // ---- moving between the page and one connection ----

  const show = (id) => {
    setOpen(id)
    // One that arrived for another connection has not been seen yet.
    setProblem((now) => now && now.id !== open && now.id !== id ? now : null)
    // What a finished test said was for the page it was on.
    setTesting((now) => now?.done ? null : now)
  }
  const leftFrom = useRef(null)
  const leave = () => {
    if (back) {
      back.onBack()
      return
    }
    leftFrom.current = open
    show(null)
  }
  const oneId = one?.id ?? null
  useEffect(() => {
    if (oneId) {
      oneRef.current?.focus({ preventScroll: true })
      const page = pageRef.current
      // The web console scrolls a panel around the one Settings has.
      const panels = [page?.closest('.stg-panel'), page?.closest('.wst-content')].filter(Boolean)
      if (panels.length) for (const panel of panels) panel.scrollTop = 0
      else page?.scrollIntoView({ block: 'start' })
    } else if (leftFrom.current) {
      // Back where they were in the list.
      pageRef.current?.querySelector(`[data-connection="${CSS.escape(leftFrom.current)}"]`)?.focus()
      leftFrom.current = null
    }
  }, [oneId])

  // The page that held the focus is gone with the connection.
  const [removed, setRemoved] = useState(0)
  useEffect(() => {
    if (removed) addedRef.current?.focus({ preventScroll: true })
  }, [removed])

  // ---- changes ----

  const change = async (id, key, body) => {
    if (pending) return
    setPending(key)
    setProblem(null)
    // A result from before the change no longer describes it.
    setTesting((now) => now?.done ? null : now)
    try {
      const saved = await api.updateConnection(id, body)
      if (saved?.id) applyConnection(deviceId, saved)
      // The machine clears an earlier default itself, on another connection.
      if (key.startsWith('start:') || !saved?.id) await reload()
    } catch (err) {
      if (alive.current) setProblem({ id, text: errorCopy(err) })
    } finally {
      if (alive.current) setPending(null)
    }
  }

  const sayOfModel = (id, model, result) =>
    setModelTests((now) => ({ ...now, [id]: { ...now[id], [model]: result } }))

  const runTest = async ({ id, model }) => {
    const run = new AbortController()
    testRun.current = run
    const say = (text) => model ? sayOfModel(id, model, { state: 'running', text: 'Testing…' }) : setTesting({ id, text })
    say('Testing…')
    try {
      const started = await api.startConnectionCheck({ connectionId: id, model })
      if (!started?.check_id) throw new Error('The test did not start.')
      const answer = await followCheck(
        () => api.connectionCheck(started.check_id, { signal: run.signal }),
        (beat) => { if (!model) say(stepAnnouncement(beat) || 'Testing…') },
        { signal: run.signal },
      )
      if (run.signal.aborted) return
      const list = await reload()
      if (!alive.current) return
      if (!list) setProblem({ id, text: 'The test finished, but this page could not be refreshed and may be out of date.' })
      const failed = failedStep(answer)
      if (model) sayOfModel(id, model, modelTestResult(failed))
      else setTesting(failed ? null : { id, text: 'It works.', done: true })
    } catch (err) {
      if (run.signal.aborted) return
      if (model) sayOfModel(id, model, { state: 'failed', text: 'Not tested', detail: errorCopy(err) })
      else {
        setTesting(null)
        setProblem({ id, text: errorCopy(err) })
      }
    } finally {
      if (testRun.current === run) testRun.current = null
    }
  }

  /** Tests one model, or the whole connection when none is named. */
  const test = async (connection, model = null) => {
    const { id } = connection
    if (testQueue.current.some((job) => job.id === id && job.model === model)) return
    setProblem(null)
    if (model) sayOfModel(id, model, { state: 'waiting', text: 'Waiting…' })
    else {
      setTesting({ id, text: 'Testing…' })
      // What single models said was before whatever this test is for.
      setModelTests((now) => ({
        ...now,
        [id]: Object.fromEntries(Object.entries(now[id] ?? {}).filter(([, { state }]) => state === 'waiting' || state === 'running')),
      }))
    }
    testQueue.current.push({ id, model })
    if (testRun.current) return
    while (testQueue.current.length) await runTest(testQueue.current.shift())
  }

  const signInAgain = async (connection) => {
    setProblem(null)
    try {
      const reply = await api.appAccounts('codex')
      const account = reply?.accounts?.find((entry) => entry.id === connection.id)
        ?? reply?.accounts?.find((entry) => entry.auth_kind === CHATGPT_PLAN && entry.label === connection.account_label)
      if (!alive.current) return
      if (account) setDialog({ kind: 'signin', account })
      else setProblem({ id: connection.id, text: 'Its account is no longer on this computer. Remove it here, then add ChatGPT again.' })
    } catch (err) {
      if (alive.current) setProblem({ id: connection.id, text: errorCopy(err) })
    }
  }

  const act = (connection, kind) => {
    if (kind === 'enabled') void change(connection.id, 'enabled', { enabled: connection.enabled === false })
    else if (kind === 'signin') void signInAgain(connection)
    else setDialog({ kind, connection })
  }
  const turnApp = (connection, appId, on) => {
    if (needsChatGptDisclosure(connection, appId, on)) setDialog({ kind: 'disclosure', connection, appId })
    else void change(connection.id, `app:${appId}`, { apps: { [appId]: { enabled: on } } })
  }

  const saveEditor = async (value) => {
    const { kind, connection, appId } = dialog
    if (kind === 'remove') {
      testQueue.current = testQueue.current.filter((job) => job.id !== connection.id)
      await api.removeConnection(connection.id)
      await reload()
      if (!alive.current) return
      setSaid(`${connection.name} removed`)
      setDialog(null)
      if (back) {
        back.onBack()
        return
      }
      show(null)
      setRemoved((n) => n + 1)
      return
    }
    const saved = kind === 'rename' ? await api.updateConnection(connection.id, { name: value })
      : kind === 'key' ? await api.setConnectionKey(connection.id, value)
        : await api.updateConnection(connection.id, { apps: { [appId]: { enabled: true } } })
    if (saved?.id) applyConnection(deviceId, saved)
    else await reload()
    if (!alive.current) return
    setDialog(null)
    if (kind === 'key') void test(saved?.id ? saved : connection)
  }

  const added = (connection) => {
    applyConnection(deviceId, connection)
    setDialog(null)
    setSaid(`${connection.name} added`)
    void reload()
    onConnected?.(connection)
    // For a plugin the answer is the voice rows, if it has a voice at all.
    const speaks = (connection.models ?? []).some((model) => ['speech_to_text', 'text_to_speech'].includes(model.type))
    if (!(voice || dialog?.voice) || !speaks) show(connection.id)
  }

  // ---- what is on screen ----

  const empty = here && connections?.length === 0
  // Rows that arrive later would push the list down under the pointer.
  const appsToCome = part !== 'voice' && !harnesses && !appsError && connections?.length > 0
  const starts = connections?.length ? startRows({ apps, connections, sharing: chatgptSharing }) : []
  const dialogs = dialog && (
    dialog.kind === 'add' ? (
      <ConnectModels
        api={api}
        deviceId={deviceId}
        machineName={machineName}
        voice={dialog.voice}
        signInAtOnce={dialog.signIn}
        connections={connections}
        chatgpt={chatgpt}
        web={web}
        refreshConnections={refreshConnections}
        onSaved={added}
        onClose={() => setDialog(null)}
      />
    ) : dialog.kind === 'signin' ? (
      <SignInModal
        harnessId="codex"
        deviceId={deviceId}
        machineName={machineName}
        accountId={dialog.account.id}
        accountLabel={dialog.account.label}
        authKind={CHATGPT_PLAN}
        app={harnesses?.find((entry) => entry.id === 'codex')}
        signInMethods={harnesses?.find((entry) => entry.id === 'codex')?.sign_in_methods}
        web={web}
        onDone={() => {
          setDialog(null)
          void reload()
        }}
      />
    ) : (
      <ConnectionEditor
        key={`${dialog.kind}:${dialog.connection.id}`}
        kind={dialog.kind}
        connection={dialog.connection}
        appName={dialog.appId ? harnessLabel(dialog.appId, apps) : null}
        onSave={saveEditor}
        onClose={() => setDialog(null)}
      />
    )
  )

  const startApp = one && onUseModel && here ? startingApp(one, { apps, chatgptSharing }) : null

  return (
    <div className="dv-apps-pane-scroll" ref={place}>
      <div className="mdl-page" ref={pageRef}>
        <span className="mdl-sr" role="status">{said}</span>
        {(!connections && !loadError) || appsToCome ? (
          <div className="mdl-loading" role="status"><span className="mdl-sr">Loading models…</span></div>
        ) : !connections ? (
          <div className="mdl-notice" data-tone="warn" role="alert">
            <p><strong>These models could not be loaded.</strong><span>{connectionsProblem(loadError)}</span></p>
            <button type="button" className="dv-act" onClick={reload} disabled={loading}>Try again</button>
          </div>
        ) : one ? (
          <ConnectionPage
            key={one.id}
            connection={one}
            headingRef={oneRef}
            apps={apps}
            chatgptSharing={chatgptSharing}
            testing={testing?.id === one.id ? testing : null}
            modelTests={modelTests[one.id]}
            pending={pending}
            error={problem?.id === one.id ? problem.text : null}
            readOnlyNote={!here && isChatGpt(one) ? `ChatGPT can only be changed in RMA on ${machineName ?? 'that machine'}.` : null}
            canSignIn={chatgpt.available}
            signInReason={chatgpt.reason}
            backLabel={back?.label}
            onBack={leave}
            onStart={startApp && (() => onUseModel({ harness: startApp, model: openingModel(one), source: one.id }))}
            onTest={(model) => test(one, model)}
            onApp={(appId, on) => turnApp(one, appId, on)}
            onModelType={(modelId, type) => change(one.id, `model:${modelId}`, { modelTypes: { [modelId]: type } })}
            onAction={(kind) => act(one, kind)}
          />
        ) : (
          <>
            {problem && <p className="mdl-line-error" role="alert"><span className="pv">{connections.find((entry) => entry.id === problem.id)?.name ?? 'Models'}</span>: {problem.text}</p>}
            {loadError && (
              <div className="mdl-notice" data-tone="warn" role="alert">
                <p><strong>This list may be out of date.</strong><span>{connectionsProblem(loadError)}</span></p>
                <button type="button" className="dv-act" onClick={reload} disabled={loading}>Try again</button>
              </div>
            )}

            {part !== 'voice' && !harnesses && appsError && connections.length > 0 && (
              <div className="mdl-notice" data-tone="warn" role="alert">
                <p><strong>What new chats run on could not be loaded.</strong><span>{appsError}</span></p>
                {onRetryApps && <button type="button" className="dv-act" onClick={onRetryApps}>Try again</button>}
              </div>
            )}
            {part !== 'voice' && starts.length > 0 && (
              <section aria-label="What new chats run on">
                <div className="mdl-side">
                  <h3>New chats run on</h3>
                  <p className="mdl-quiet">You can still pick another model in any chat.</p>
                </div>
                <StartList
                  rows={starts}
                  pending={pending}
                  onChoose={(row, source) => {
                    const next = startChange(row, source)
                    if (next) void change(next.id, `start:${row.app}`, { apps: { [row.app]: next.app } })
                  }}
                />
              </section>
            )}

            {part !== 'voice' && <section aria-label="Models you added" data-stg="models-manage" ref={addedRef} tabIndex={-1}>
              {empty ? (
                <>
                  <div className="mdl-side">
                    <h3>Add models</h3>
                    <p className="mdl-quiet">Your Apps already have their own. These come on top.</p>
                  </div>
                  <div className="mdl-options">
                    <button type="button" className="mdl-option" disabled={!chatgpt.available} onClick={() => setDialog({ kind: 'add', signIn: true })}>
                      <ModelMark maker="openai" size={22} />
                      <span><strong>Use your ChatGPT plan</strong><small>{chatgpt.available ? "For Codex. Use counts as RMA in ChatGPT, against your plan's normal limits." : chatgpt.reason}</small></span>
                      <CaretRight size={14} aria-hidden="true" />
                    </button>
                    <button type="button" className="mdl-option" data-stg="models-connect" onClick={() => setDialog({ kind: 'add' })}>
                      <HardDrives size={22} aria-hidden="true" />
                      <span><strong>Use your own server</strong><small>Ollama, LM Studio, or any address you have.</small></span>
                      <CaretRight size={14} aria-hidden="true" />
                    </button>
                  </div>
                </>
              ) : (
                <>
                  <div className="mdl-side">
                    <h3>Added by you</h3>
                    <p className="mdl-quiet">Models from your ChatGPT plan or your own servers.</p>
                  </div>
                  {(connections.length > 0 || here) && <ul className="mdl-list mdl-card">
                    {connections.map((connection) => {
                      const status = testing?.id === connection.id && !testing.done
                        ? { text: 'Testing…', tone: 'quiet' }
                        : connectionStatus(connection, { apps, chatgptSharing })
                      return (
                        <li key={connection.id} data-stg={`connection-${connection.id}`}>
                          <button type="button" className="mdl-item" data-connection={connection.id} onClick={() => show(connection.id)}>
                            <span className="mdl-mark" aria-hidden="true">
                              {isChatGpt(connection) ? <ModelMark maker="openai" size={18} /> : <HardDrives size={18} />}
                            </span>
                            <span className="mdl-item-name pv">
                              <strong>{connection.name}</strong>
                              <small>{connectionDetail(connection)}</small>
                            </span>
                            <span className="mdl-item-status" data-tone={status.tone}>
                              {status.tone === 'warn' && <Warning size={14} weight="fill" aria-hidden="true" />}
                              {status.text}
                            </span>
                            <CaretRight size={13} aria-hidden="true" />
                          </button>
                        </li>
                      )
                    })}
                    {here && (
                      <li>
                        <button type="button" className="mdl-item mdl-item-add" data-stg="models-connect" onClick={() => setDialog({ kind: 'add' })}>
                          <span className="mdl-mark" aria-hidden="true"><Plus size={18} /></span>
                          Add a ChatGPT plan or server
                        </button>
                      </li>
                    )}
                  </ul>}
                  {!here && <p className={`mdl-quiet ${connections.length ? 'mdl-foot-note' : 'mdl-card mdl-none'}`}>To add one, open RMA on {machineName ? <span className="pv">{machineName}</span> : 'that machine'}. Keys and sign-ins stay there.</p>}
                </>
              )}
            </section>}

            {part !== 'models' && <section aria-label="Voice" data-stg="voice-servers" ref={voiceRef}>
              {!part && <div className="mdl-side"><h3>Voice</h3></div>}
              <VoiceDefaults
                api={api}
                connections={connections}
                plugins={plugins}
                onConnect={here ? () => setDialog({ kind: 'add', voice: true }) : null}
                canMove={here}
                onMoved={reload}
                declined={declined}
                onDecline={(plugin) => setDeclined((now) => [...now, plugin])}
              />
            </section>}
          </>
        )}
      </div>
      {host && dialogs && createPortal(dialogs, host)}
    </div>
  )
}

/** Each App and the one thing to choose for it. */
function StartList({ rows, pending, onChoose }) {
  const menus = useAnchoredPicker('model-start')
  return (
    <div className="mdl-default-list mdl-card">
      {rows.map((row) => (
        <div className="mdl-default" key={row.app}>
          <span className="mdl-default-app"><HarnessMark harness={row.app} size={18} />{row.name}</span>
          <button
            type="button"
            className="dv-select mdl-default-value"
            aria-label={`New ${row.name} chats run on: ${row.value}${row.problem ? `. ${row.problem}` : ''}`}
            aria-busy={pending === `start:${row.app}` || undefined}
            data-own={!row.source || undefined}
            title={row.problem ?? undefined}
            {...menus.trigger(row.app)}
          >
            {row.problem && <Warning size={14} weight="fill" aria-hidden="true" />}
            <span>{row.value}</span>
            <CaretDown size={12} aria-hidden="true" />
          </button>
          {menus.isOpen(row.app) && (
            <PickerMenu
              label={`New ${row.name} chats run on`}
              hideSearch
              items={row.choices}
              selectedId={row.source ?? APP_SOURCE}
              onChoose={(id) => {
                menus.close()
                onChoose(row, id)
              }}
              {...menus.menu}
            />
          )}
        </div>
      ))}
    </div>
  )
}

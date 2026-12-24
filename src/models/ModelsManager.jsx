// The Models tab of the Apps manager: every model source on one machine, the
// Apps each works in, and the defaults.

import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { Plus } from '@phosphor-icons/react'
import { useConsole } from '../state/console.jsx'
import { errorCopy } from '../error-copy.js'
import { hasTauri, isMobile } from '../platform.js'
import SignInModal from '../SignInModal.jsx'
import { CHATGPT_PLAN, codexSignInChoices } from '../app-accounts.js'
import { harnessLabel } from '../harness-names.js'
import ConnectionRow from './ConnectionRow.jsx'
import ConnectionEditor from './ConnectionEditor.jsx'
import ConnectModels from './ConnectModels.jsx'
import VoiceDefaults from './VoiceDefaults.jsx'
import { isChatGpt, modelsToCome, needsChatGptDisclosure } from './connections.js'
import { connectionsProblem } from './connections-cache.js'
import './models.css'

const ASK_AGAIN_MS = 1500
const MOST_ASKS = 8

/**
 * `harnesses` is the machine's own App list, or null while it loads. With
 * `connectAtOnce` the connect dialog opens over the tab, once: `onConnectSeen`
 * tells the window not to ask again when this tab comes back. `onConnected`
 * hears about each connection saved there. `openAt` is the connection whose
 * row starts open.
 */
export default function ModelsManager({
  deviceId = null,
  machineName = null,
  harnesses = null,
  web = false,
  connectAtOnce = false,
  onConnectSeen = null,
  onConnected = null,
  openAt = null,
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
  const [expanded, setExpanded] = useState(null)
  const [pending, setPending] = useState(null)
  const [rowError, setRowError] = useState(null)
  const [dialog, setDialog] = useState(null)
  const [said, setSaid] = useState('')
  const [arrived, setArrived] = useState(null)
  // Dialogs open beside the manager's own panel, inside its layer.
  const [host, setHost] = useState(null)
  const place = useCallback((node) => {
    if (node) setHost(node.closest('.dv-modal-backdrop') ?? document.body)
  }, [])
  const listRef = useRef(null)
  const headingRef = useRef(null)
  const alive = useRef(true)
  useEffect(() => {
    alive.current = true
    return () => { alive.current = false }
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

  const opening = useRef(openAt)
  useEffect(() => {
    setExpanded(opening.current)
    opening.current = null
    setDialog(null)
    setRowError(null)
    void reload()
  }, [reload])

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

  const openConnect = useCallback(() => setDialog({ kind: 'connect' }), [])
  const autoConnect = useRef(connectAtOnce && here)
  useEffect(() => {
    if (!autoConnect.current || !host) return
    autoConnect.current = false
    openConnect()
  }, [host, openConnect])
  useEffect(() => {
    if (connectAtOnce) onConnectSeen?.()
  }, [connectAtOnce, onConnectSeen])

  const codex = harnesses?.find((entry) => entry.id === 'codex')
  const planHere = hasTauri && !isMobile && !web && here && codexSignInChoices(codex?.sign_in_methods, {
    browserHere: true, named: false, newAccount: true, allowNamedAccounts: codex?.app_accounts_supported === true,
  }).includes(CHATGPT_PLAN)
  const chatgpt = {
    available: planHere,
    reason: harnesses && codex?.available !== true ? 'Install Codex first. RMA signs in to ChatGPT through it.'
      : hasTauri ? 'Update Codex to sign in with a ChatGPT plan.'
        : 'Sign in from the RMA desktop app on this computer.',
  }

  // ---- changes ----

  const change = async (connection, key, body) => {
    if (pending) return
    setPending({ id: connection.id, key })
    setRowError(null)
    try {
      const saved = await api.updateConnection(connection.id, body)
      if (saved?.id) applyConnection(deviceId, saved)
      else await reload()
    } catch (err) {
      if (alive.current) {
        setExpanded(connection.id)
        setRowError({ id: connection.id, text: errorCopy(err) })
      }
    } finally {
      if (alive.current) setPending(null)
    }
  }

  const turnApp = (connection, appId, on) => {
    if (pending) return
    if (needsChatGptDisclosure(connection, appId, on)) setDialog({ kind: 'disclosure', connection, appId })
    else void change(connection, `app:${appId}`, { apps: { [appId]: { enabled: on } } })
  }

  const signInAgain = async (connection) => {
    setRowError(null)
    try {
      const reply = await api.appAccounts('codex')
      const account = reply?.accounts?.find((entry) => entry.id === connection.id)
        ?? reply?.accounts?.find((entry) => entry.auth_kind === CHATGPT_PLAN && entry.label === connection.account_label)
      if (!alive.current) return
      if (account) setDialog({ kind: 'signin', account })
      else {
        setExpanded(connection.id)
        setRowError({ id: connection.id, text: 'Its account is no longer on this computer. Remove this connection, then connect ChatGPT again.' })
      }
    } catch (err) {
      if (!alive.current) return
      setExpanded(connection.id)
      setRowError({ id: connection.id, text: errorCopy(err) })
    }
  }

  const act = (connection, kind) => {
    if (kind === 'enabled') void change(connection, 'enabled', { enabled: connection.enabled === false })
    else if (kind === 'signin') void signInAgain(connection)
    else if (kind === 'retry' || kind === 'model') setDialog({ kind: 'test', connection })
    else setDialog({ kind, connection })
  }

  const saveEditor = async (value) => {
    const { kind, connection, appId } = dialog
    if (kind === 'remove') {
      await api.removeConnection(connection.id)
      await reload()
      if (!alive.current) return
      setSaid(`${connection.name} removed`)
      setExpanded(null)
      setDialog(null)
      setArrived({ id: null })
      return
    }
    const saved = kind === 'rename' ? await api.updateConnection(connection.id, { name: value })
      : kind === 'key' ? await api.setConnectionKey(connection.id, value)
        : await api.updateConnection(connection.id, { apps: { [appId]: { enabled: true } } })
    if (saved?.id) applyConnection(deviceId, saved)
    else await reload()
    if (!alive.current) return
    setDialog(kind === 'key' ? { kind: 'test', connection: saved?.id ? saved : connection, startAtOnce: true } : null)
  }

  const connected = (connection) => {
    applyConnection(deviceId, connection)
    setDialog(null)
    setExpanded(connection.id)
    setSaid(connection.last_check?.ok === false ? `${connection.name} saved for later` : `${connection.name} connected`)
    void reload()
    onConnected?.(connection)
    setArrived({ id: connection.id })
  }
  // The new row is the answer to what was just done, so it takes the keyboard,
  // after the closing dialog has handed it back.
  useEffect(() => {
    if (!arrived) return
    // A removed row leaves the keyboard at the top of the list it was in.
    if (arrived.id === null) {
      headingRef.current?.focus({ preventScroll: true })
      return
    }
    const row = listRef.current?.querySelector(`[data-connection="${CSS.escape(arrived.id)}"]`)
    row?.scrollIntoView({ block: 'nearest' })
    row?.querySelector('.mdl-row-toggle')?.focus({ preventScroll: true })
  }, [arrived])

  // A test can end in another step: a new key, or signing in again.
  const tested = (next = null) => {
    if (next === 'key') setDialog((open) => open && { kind: 'key', connection: open.connection })
    else if (next === 'signin') void signInAgain(dialog.connection)
    else void reload()
  }

  const setStart = async (appId, connectionId, previousId) => {
    const saved = await api.updateConnection(connectionId ?? previousId, { apps: { [appId]: { is_default: Boolean(connectionId) } } })
    if (saved?.id) applyConnection(deviceId, saved)
    // The machine clears the App's earlier default, which is another row.
    await reload()
  }

  const list = connections ?? []
  const first = !connections && !loadError
  const dialogs = dialog && (
    dialog.kind === 'connect' || dialog.kind === 'test' ? (
      <ConnectModels
        key={`${dialog.kind}:${dialog.connection?.id ?? ''}`}
        api={api}
        deviceId={deviceId}
        machineName={machineName}
        connection={dialog.connection ?? null}
        startAtOnce={dialog.startAtOnce === true}
        connections={connections}
        apps={apps}
        chatgpt={chatgpt}
        canDetect={here}
        web={web}
        refreshConnections={refreshConnections}
        onSaved={connected}
        onTested={tested}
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
        allowNamedAccounts
        signInMethods={codex?.sign_in_methods}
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

  return (
    <div className="dv-apps-pane-scroll" ref={place}>
      <div className="mdl-page">
        <section aria-label="Connected models">
          <div className="mdl-head">
            <div>
              <h3 ref={headingRef} tabIndex={-1}>Models</h3>
              <p>Connect a source once, then pick it in any App.</p>
            </div>
            {here && (
              <button type="button" className="dv-act dv-apps-primary" onClick={openConnect}>
                <Plus size={15} weight="bold" aria-hidden="true" />Connect models
              </button>
            )}
          </div>
          {!here && <p className="mdl-quiet">To add a source, open RMA on {machineName ? <span className="pv">{machineName}</span> : 'that machine'}. Keys and sign-ins stay there.</p>}
          <span className="mdl-sr" role="status">{said}</span>

          {first ? (
            <div className="mdl-loading" role="status"><span className="mdl-sr">Loading models…</span></div>
          ) : !connections ? (
            <div className="mdl-notice" data-tone="warn" role="alert">
              <p><strong>These models could not be loaded.</strong><span>{connectionsProblem(loadError)}</span></p>
              <button type="button" className="dv-act" onClick={reload} disabled={loading}>Try again</button>
            </div>
          ) : list.length === 0 ? (
            <div className="mdl-empty">
              <strong>No models connected</strong>
              <p>Apps use their own models until you connect a source here.</p>
            </div>
          ) : (
            <ul className="mdl-list" ref={listRef}>
              {list.map((connection) => {
                const readOnly = !here && isChatGpt(connection)
                return (
                  <ConnectionRow
                    key={connection.id}
                    connection={connection}
                    expanded={expanded === connection.id}
                    onToggle={() => setExpanded((open) => open === connection.id ? null : connection.id)}
                    apps={apps}
                    chatgptSharing={chatgptSharing}
                    pending={pending?.id === connection.id ? pending.key : null}
                    error={rowError?.id === connection.id ? rowError.text : null}
                    readOnly={readOnly}
                    readOnlyNote={readOnly ? `ChatGPT can only be changed in RMA on ${machineName ?? 'that machine'}.` : null}
                    canSignIn={planHere}
                    onApp={(appId, on) => turnApp(connection, appId, on)}
                    onModelType={(modelId, type) => change(connection, `model:${modelId}`, { modelTypes: { [modelId]: type } })}
                    onAction={(kind) => act(connection, kind)}
                  />
                )
              })}
            </ul>
          )}
          {connections && loadError && (
            <div className="mdl-notice" data-tone="warn" role="alert">
              <p><strong>This list may be out of date.</strong><span>{connectionsProblem(loadError)}</span></p>
              <button type="button" className="dv-act" onClick={reload} disabled={loading}>Try again</button>
            </div>
          )}
        </section>

        {connections && (
          <VoiceDefaults
            api={api}
            connections={connections}
            apps={apps}
            plugins={plugins}
            onConnect={here ? openConnect : null}
            onStart={setStart}
            canMove={here}
            onMoved={reload}
          />
        )}
      </div>
      {host && dialogs && createPortal(dialogs, host)}
    </div>
  )
}

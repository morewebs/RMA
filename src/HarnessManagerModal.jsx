import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { ArrowsClockwise, CaretDown, CaretLeft, CaretRight, Cube, Desktop, DownloadSimple, Plug, X } from '@phosphor-icons/react'
import { usePhoneLayout } from './phone-layout.js'
import { useConsole } from './state/console.jsx'
import { HarnessMark } from './brand-marks.jsx'
import { appsInventoryFor, harnessRows, selectedApp } from './harness-manager.js'
import { keysStayHere } from './app-accounts.js'
import { machinePickerItems } from './cloud.js'
import { hasTauri, isMobile } from './platform.js'
import BetaTag from './BetaTag.jsx'
import { appTag } from './harness-names.js'
import PickerMenu from './PickerMenu.jsx'
import { useAnchoredPicker } from './use-anchored-picker.js'
import SignInModal from './SignInModal.jsx'
import AppAccounts, { KeptAccounts } from './AppAccounts.jsx'
import AppTiles from './AppTiles.jsx'
import { useAppUsage } from './UsageDetails.jsx'
import { USAGE_APPS } from './app-usage.js'
import { addChoices } from './app-providers.js'
import AppSettingsPanel from './AppSettingsPanel.jsx'
import { RowGroup } from './AppSettingRows.jsx'
import Toggle from './Toggle.jsx'
import AcpManagerSection from './AcpManagerSection.jsx'
import ModelsManager from './models/ModelsManager.jsx'
import ConnectModels from './models/ConnectModels.jsx'
import { CONNECTABLE_APPS, serverRows } from './models/connections.js'
import './devices.css'
import './apps-manager.css'
import { useBack } from './use-back.js'
import { useDialog } from './dialog-focus.js'
import { errorCopy } from './error-copy.js'

// The window shows one of these. Models is also a line under the Apps.
const PAGES = { apps: 'Apps', models: 'Models' }
const ALL_MODELS = '__models__'

export default function HarnessManagerModal({
  onClose,
  initialDeviceId = null,
  initialHarnessId = null,
  // The page it opens on ('voice' is the voice part of Models), and whether it
  // goes straight to adding.
  // `onConnected(connection)` hears about a source saved there.
  initialTab = 'apps',
  initialConnect = false,
  onConnected = null,
  // The connection whose page is shown first.
  initialConnection = null,
  // Starts a chat on a connected model, or null where none can start.
  onUseModel = null,
  stacked = false,
  web = false,
}) {
  const panelRef = useRef(null)
  const [pickerOpen, setPickerOpen] = useState(false)
  const [modalBusy, setModalBusy] = useState(false)
  const dismissPickerRef = useRef(null)

  const closeOrWait = useCallback(() => {
    if (pickerOpen && dismissPickerRef.current) dismissPickerRef.current()
    else if (!modalBusy) onClose()
  }, [modalBusy, onClose, pickerOpen])

  useBack(true, closeOrWait)
  useDialog(panelRef, closeOrWait)

  return (
    <div
      className={`dv-modal-backdrop dv-apps-backdrop${stacked ? ' dv-hm-stack' : ''}`}
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) closeOrWait()
      }}
    >
      <AppsManager
        refNode={panelRef}
        embedded={false}
        initialDeviceId={initialDeviceId}
        initialHarnessId={initialHarnessId}
        initialTab={initialTab}
        initialConnect={initialConnect}
        onConnected={onConnected}
        initialConnection={initialConnection}
        onUseModel={onUseModel}
        web={web}
        onClose={closeOrWait}
        onBusyChange={setModalBusy}
        onPickerOpenChange={setPickerOpen}
        dismissPickerRef={dismissPickerRef}
      />
    </div>
  )
}

export function AppsManager({
  embedded = false,
  // Settings on a wide window: every App as a tile over the chosen one's details.
  tiles = false,
  refNode = null,
  initialDeviceId = null,
  initialHarnessId = null,
  selectionNonce = 0,
  initialTab = 'apps',
  initialConnect = false,
  onConnected = null,
  initialConnection = null,
  onUseModel = null,
  web = false,
  onClose = null,
  onBusyChange = null,
  onPickerOpenChange = null,
  dismissPickerRef = null,
}) {
  const appPane = useRef(null)
  const screen = usePhoneLayout() && !embedded
  const {
    capabilities,
    devices,
    devicesAnswered,
    thisDevice,
    apiFor,
    modelsFor,
    refreshModels,
    installHarness,
    updateHarness,
    checkAppUpdates,
    refreshCloud,
    machineId,
  } = useConsole()
  const remoteOnly = isMobile || web
  const targets = machinePickerItems(devices, thisDevice, { phone: remoteOnly })
  const [deviceId, setDeviceId] = useState(() => {
    if (initialDeviceId && initialDeviceId !== thisDevice) return initialDeviceId
    if (remoteOnly) return machineId ?? targets.find((entry) => entry.online)?.id ?? targets[0]?.id ?? null
    return null
  })
  useEffect(() => {
    if (initialDeviceId !== undefined && initialDeviceId !== null) {
      setDeviceId(initialDeviceId === thisDevice ? null : initialDeviceId)
    } else if (!remoteOnly && initialDeviceId === null && embedded) {
      setDeviceId(null)
    }
  }, [embedded, initialDeviceId, remoteOnly, thisDevice])
  const [tab, setTab] = useState(initialTab === 'voice' ? 'models' : initialTab)
  const showModels = tab !== 'apps'
  // Where Back leads: the Apps page that opened this one, else out.
  const backToApps = initialTab === 'apps' && showModels
  const [connectAtOnce, setConnectAtOnce] = useState(initialConnect)
  const connectSeen = useCallback(() => setConnectAtOnce(false), [])
  // A server or plan of the chosen App, on a page of its own in its place.
  const [source, setSource] = useState(null)
  const [picker, setPicker] = useState(null)
  const dismissPicker = useCallback(() => setPicker(null), [])
  useEffect(() => {
    onPickerOpenChange?.(Boolean(picker))
  }, [onPickerOpenChange, picker])
  useEffect(() => {
    if (dismissPickerRef) dismissPickerRef.current = dismissPicker
  }, [dismissPicker, dismissPickerRef])
  const [appId, setAppId] = useState(initialHarnessId)
  // An App's save bar goes under what scrolls, so it moves nothing in it.
  const [saveSlot, setSaveSlot] = useState(null)
  const paneToTop = useCallback(() => {
    if (appPane.current) appPane.current.scrollTop = 0
  }, [])
  useEffect(() => {
    if (initialHarnessId) setAppId(initialHarnessId)
  }, [initialHarnessId, selectionNonce])
  const [confirming, setConfirming] = useState(null)
  const [signInFor, setSignInFor] = useState(null)
  const [inventory, setInventory] = useState(null)
  const [revision, setRevision] = useState(0)
  const [accountRevision, setAccountRevision] = useState(0)
  const [installs, setInstalls] = useState(() => new Map())
  const [updates, setUpdates] = useState(() => new Map())
  const [checkingUpdates, setCheckingUpdates] = useState(false)
  const [updateCheckNote, setUpdateCheckNote] = useState(null)
  const target = targets.find((entry) => entry.id === deviceId)
  const online = Boolean(target?.online)
  const activeInstall = installs.get(deviceId)
  const activeUpdate = updates.get(deviceId)
  const canClose = !Array.from(installs.values()).some((entry) => entry.busy)
    && !Array.from(updates.values()).some((entry) => entry.busy)
  useEffect(() => {
    onBusyChange?.(!canClose)
  }, [canClose, onBusyChange])

  const fetchedInventory = appsInventoryFor(inventory, deviceId, online)
  const fallbackView = useMemo(() => {
    if (fetchedInventory?.view || fetchedInventory?.error) return null
    if (deviceId == null && capabilities?.harnesses?.length) {
      return { harnesses: capabilities.harnesses, installable: null }
    }
    return null
  }, [capabilities?.harnesses, deviceId, fetchedInventory])
  const current = fetchedInventory ?? (fallbackView ? { deviceId, view: fallbackView, error: null } : null)
  const rows = current?.view ? harnessRows(current.view, current.view.installable) : []
  const canManageAcp = online && Boolean(target)
  const acpSelected = canManageAcp && appId === '__acp__'
  const app = acpSelected ? null : selectedApp(rows, appId)
  const serverInstalling = rows.some((row) => row.installing)
  const serverUpdating = rows.some((row) => row.updating)
  const installBlocked = Boolean(activeInstall?.busy || activeInstall?.checking || serverInstalling || activeUpdate?.busy || serverUpdating)
  const updateBlocked = installBlocked || checkingUpdates
  const scope = JSON.stringify([deviceId, acpSelected ? '__acp__' : app?.id])

  useEffect(paneToTop, [paneToTop, scope])

  useEffect(() => {
    if (!online) return
    let cancelled = false
    apiFor(deviceId).machines().then((list) => {
      if (cancelled) return
      // The daemon can know about machines that are still enrolling. Use
      // the view identifying the machine that actually answered the call.
      const view = (list ?? []).find((entry) => entry.machine?.this_machine)
      setInventory({
        deviceId,
        view,
        error: view ? null : 'This machine did not return its App list.',
      })
    }).catch((err) => {
      if (!cancelled) setInventory({ deviceId, error: errorCopy(err) })
    }).finally(() => {
      if (!cancelled && activeInstall?.checking) {
        setInstalls((prev) => new Map(prev).set(deviceId, { ...activeInstall, checking: false }))
      }
      if (!cancelled && activeUpdate?.checking) {
        setUpdates((prev) => new Map(prev).set(deviceId, { ...activeUpdate, checking: false }))
      }
    })
    return () => { cancelled = true }
  }, [apiFor, deviceId, online, revision, activeInstall?.revision, activeUpdate?.revision])

  useEffect(() => {
    if (!serverInstalling && !serverUpdating) return
    const timer = setTimeout(() => setRevision((n) => n + 1), 2500)
    return () => clearTimeout(timer)
  }, [deviceId, current, serverInstalling, serverUpdating])

  // The machine asks an App that is still to answer by itself, so its row is
  // read again until it has.
  const appCheck = online ? app?.accounts?.check : null
  useEffect(() => {
    if (!appCheck) return
    const timer = setTimeout(() => setRevision((n) => n + 1), appCheck === 'pending' ? 2500 : 10_000)
    return () => clearTimeout(timer)
  }, [appCheck, current])

  const install = async (harnessId, options) => {
    const machineId = current?.view?.machine?.id
    if (!machineId || installBlocked) return
    setConfirming(null)
    setInstalls((prev) => new Map(prev).set(deviceId, { ...activeInstall, busy: harnessId, error: null }))
    let error = null
    try {
      await installHarness(machineId, harnessId, { ...options, deviceId })
    } catch (err) {
      error = { harnessId, message: errorCopy(err) }
    } finally {
      // Even a disconnected request may have reached the installer. Refresh
      // its machine before offering another attempt.
      setInstalls((prev) => new Map(prev).set(deviceId, {
        error,
        checking: true,
        revision: (activeInstall?.revision ?? 0) + 1,
      }))
    }
  }

  const runUpdate = async (harnessId) => {
    const machineId = current?.view?.machine?.id
    if (!machineId || installBlocked) return
    setUpdateCheckNote(null)
    setUpdates((prev) => new Map(prev).set(deviceId, { ...activeUpdate, busy: harnessId, error: null }))
    let error = null
    try {
      await updateHarness(machineId, harnessId, { deviceId })
    } catch (err) {
      error = { harnessId, message: errorCopy(err) }
    } finally {
      setUpdates((prev) => new Map(prev).set(deviceId, {
        error,
        checking: true,
        revision: (activeUpdate?.revision ?? 0) + 1,
      }))
    }
  }

  const checkAllUpdates = async () => {
    if (!online || checkingUpdates || !checkAppUpdates) return
    setCheckingUpdates(true)
    setUpdateCheckNote(null)
    try {
      const reply = await checkAppUpdates(deviceId)
      setRevision((n) => n + 1)
      const count = (reply?.harnesses ?? []).filter((h) => h.update_available).length
      setUpdateCheckNote({ label: count === 0 ? 'Up to date' : `${count} ${count === 1 ? 'update' : 'updates'} available` })
    } catch (err) {
      setUpdateCheckNote({ error: errorCopy(err) })
    } finally {
      setCheckingUpdates(false)
    }
  }

  const chooseMachine = (id) => {
    setSource(null)
    setDeviceId(id)
    dismissPicker()
    setConfirming(null)
    setUpdateCheckNote(null)
  }

  const chooseApp = (id) => {
    setSource(null)
    if (id === ALL_MODELS) setTab('models')
    else {
      setAppId(id)
      if (initialTab === 'apps') setTab('apps')
    }
    dismissPicker()
  }
  const togglePicker = (name) => setPicker((open) => open === name ? null : name)
  const beginSignIn = (harnessId, account = null, { newAccount, method } = {}) => {
    setSignInFor({ harnessId, account, newAccount, method, deviceId, machineName: target?.name })
  }
  const confirmRow = rows.find((row) => row.id === confirming)
  const pending = !target && !devicesAnswered
  const rootProps = embedded
    ? { role: 'region' }
    : { tabIndex: -1, role: 'dialog', 'aria-modal': 'true' }
  // The Apps window lists Apps beside the details. Settings > Apps and phone
  // screens choose the App from the dropdown in the details header instead.
  const listLayout = !embedded && !screen
  // Opened for the Apps, the window keeps its list beside Models too.
  const besideModels = listLayout && initialTab === 'apps'

  const confirmDialog = confirmRow ? (
    <RuntimeConfirm
      name={confirmRow.name}
      machineName={target?.name}
      onCancel={() => setConfirming(null)}
      onConfirm={() => install(confirmRow.id, { withRuntime: true })}
    />
  ) : null

  const signInDialog = signInFor && signInFor.deviceId === deviceId ? (
    <SignInModal
      harnessId={signInFor.harnessId}
      deviceId={signInFor.deviceId}
      machineName={signInFor.machineName}
      accountId={signInFor.account?.id}
      accountLabel={signInFor.account?.label}
      authKind={signInFor.account?.auth_kind}
      identityKnown={signInFor.account?.identity_known}
      newAccount={signInFor.newAccount}
      method={signInFor.method}
      app={current?.view?.harnesses?.find((row) => row.id === signInFor.harnessId)}
      signInMethods={current?.view?.harnesses?.find((row) => row.id === signInFor.harnessId)?.sign_in_methods}
      web={web}
      onDone={() => {
        setSignInFor(null)
        setRevision((n) => n + 1)
        setAccountRevision((n) => n + 1)
      }}
    />
  ) : null

  const modelsManager = (more) => (
    <ModelsManager
      key={`${deviceId ?? 'here'}:${more.back ? more.openAt : ''}`}
      voice={initialTab === 'voice'}
      onUseModel={onUseModel}
      deviceId={deviceId}
      machineName={target.name}
      harnesses={current?.view?.harnesses ?? null}
      appsError={current?.view ? null : current?.error ?? null}
      onRetryApps={() => { setInventory(null); setRevision((n) => n + 1) }}
      web={web}
      onConnected={onConnected}
      {...more}
    />
  )
  // Back on the App's page, at the line that led away from it.
  const leaveSource = (id) => {
    setSource(null)
    setAccountRevision((n) => n + 1)
    requestAnimationFrame(() => {
      const line = appPane.current?.querySelector(`[data-server="${CSS.escape(id)}"], [data-account="${CSS.escape(id)}"] [data-picker]`)
      line?.focus({ preventScroll: true })
    })
  }

  const pane = (app || acpSelected) ? (
    <div className="dv-apps-pane">
      <div className="dv-apps-app-head" data-stg={`harness-${app?.id ?? '__acp__'}`}>
        <span className="dv-apps-app-mark" aria-hidden="true">
          {acpSelected ? <Plug size={listLayout ? 28 : 24} /> : <HarnessMark harness={app.id} size={listLayout ? 32 : 24} />}
        </span>
        <div className="dv-apps-app-title">
          {(listLayout || tiles) && <h3>{app?.name ?? 'Add another App'}<BetaTag app={app?.id} /></h3>}
          <button
            type="button"
            className="dv-apps-app-picker"
            aria-label={`Choose app · ${app?.name ?? 'Add another App'}`}
            aria-haspopup="listbox"
            aria-expanded={picker === 'app'}
            data-picker="app"
            onClick={() => togglePicker('app')}
          >
            <span>{app?.name ?? 'Add another App'}</span>
            <BetaTag app={app?.id} />
            <CaretDown size={13} />
          </button>
          {app && <AppStatus
            key={scope}
            row={app}
            api={apiFor(deviceId)}
            blocked={updateBlocked || !current?.view?.machine?.id}
            onInstallCodex={() => install(app.id)}
            onChanged={() => {
              setRevision((n) => n + 1)
              setAccountRevision((n) => n + 1)
            }}
            installing={activeInstall?.busy === app.id || app.installing}
            updating={activeUpdate?.busy === app.id || app.updating}
          />}
        </div>
        {app?.installed && app.canUpdate && (app.updateAvailable || app.updating || activeUpdate?.busy === app.id) && (
          <div className="dv-apps-app-actions">
            <button
              type="button"
              className="dv-act dv-apps-primary"
              disabled={updateBlocked || !current?.view?.machine?.id}
              onClick={() => runUpdate(app.id)}
            >
              <ArrowsClockwise
                size={15}
                className={(activeUpdate?.busy === app.id || app.updating) ? 'dv-spin' : undefined}
              />
              <span>
                {activeUpdate?.busy === app.id || app.updating
                  ? 'Updating…'
                  : app.updateAvailable && app.latestVersion
                    ? `Update to ${app.latestVersion}`
                    : 'Update'}
              </span>
            </button>
          </div>
        )}
        {picker === 'app' && (
          <PickerMenu
            label="Choose app"
            items={[
              ...rows.map((row) => ({ id: row.id, name: row.name, tag: appTag(row.id), detail: row.updateAvailable ? 'Update available' : row.statusLabel })),
              ...(canManageAcp ? [{ id: '__acp__', name: 'Add another App', detail: 'Over ACP' }] : []),
              ...(screen && initialTab === 'apps' ? [{ id: ALL_MODELS, name: 'All models' }] : []),
            ]}
            selectedId={acpSelected ? '__acp__' : app.id}
            hideSearch={rows.length < 9}
            renderIcon={(row) => row.id === '__acp__' ? <Plug size={16} aria-hidden="true" /> : row.id === ALL_MODELS ? <Cube size={16} aria-hidden="true" /> : <HarnessMark harness={row.id} size={16} />}
            onChoose={chooseApp}
            onClose={dismissPicker}
          />
        )}
      </div>
      {source && app && <div className="mdl-panel">{modelsManager({ openAt: source, back: { label: app.name, onBack: () => leaveSource(source) } })}</div>}
      {/* Kept while a server is open, so nothing typed here is lost. */}
      <div className="dv-apps-pane-scroll" ref={appPane} hidden={Boolean(source && app)}>
        {acpSelected ? <AcpManagerSection deviceId={deviceId} /> : <AppDetails
          key={scope}
          row={app}
          installBlocked={installBlocked}
          installError={activeInstall?.error?.harnessId === app.id ? activeInstall.error.message : null}
          updating={activeUpdate?.busy === app.id || app.updating}
          updateError={activeUpdate?.error?.harnessId === app.id ? activeUpdate.error.message : null}
          onInstall={() => app.action === 'install-runtime' ? setConfirming(app.id) : install(app.id)}
          onSignIn={(account, options) => beginSignIn(app.id, account, options)}
          onSaved={() => {
            setRevision((n) => n + 1)
            setAccountRevision((n) => n + 1)
            refreshCloud?.()
          }}
          deviceId={deviceId}
          apiFor={apiFor}
          machineName={target?.name}
          web={web}
          keysHere={keysStayHere({ web, phone: isMobile, deviceId, thisDevice })}
          accountRevision={accountRevision}
          methods={current?.view?.harnesses?.find((row) => row.id === app.id)?.sign_in_methods}
          harnesses={current?.view?.harnesses ?? null}
          here={hasTauri && !isMobile && !web && (deviceId == null || deviceId === thisDevice)}
          onOpenServer={setSource}
          onUpdate={() => runUpdate(app.id)}
          updateBlocked={updateBlocked || !current?.view?.machine?.id}
          loadModels={({ fresh }) => (fresh ? refreshModels(app.id, deviceId) : modelsFor(app.id, deviceId))}
          saveSlot={saveSlot}
          onPageChange={paneToTop}
        />}
      </div>
      <div className="as-save-slot" ref={setSaveSlot} />
    </div>
  ) : null

  return (
    <>
      <div
        className={`dv-modal dv-apps${embedded ? ` dv-apps--embedded${tiles ? ' dv-apps--tiled' : ''}` : listLayout ? ' dv-apps--window' : ''}`}
        ref={refNode}
        aria-label={PAGES[tab]}
        {...rootProps}
      >
        {screen && (
          <header className="dv-modal-head dv-apps-toolbar">
            <button type="button" className="dv-modal-close screen-back" disabled={!canClose && !backToApps} onClick={backToApps ? () => setTab('apps') : onClose} aria-label="Back">
              <CaretLeft />
            </button>
            <h2 className="dv-modal-title">{PAGES[tab]}</h2>
          </header>
        )}
        {/* A page inside Settings has its title already, so with one machine
            there is nothing left to say here. */}
        {!(embedded && showModels && target && targets.length <= 1) && <div className="dv-modal-head dv-apps-head">
          {listLayout && <h2 className="dv-modal-title">{PAGES[besideModels ? 'apps' : tab]}</h2>}
          <div className="dv-apps-machine">
            {targets.length > 1 || !target ? (
              <button
                type="button"
                className="dv-act dv-apps-picker"
                disabled={!targets.length}
                onClick={() => togglePicker('machine')}
                aria-haspopup="listbox"
                aria-expanded={picker === 'machine'}
                data-picker="machine"
                aria-label={`Machine · ${target?.name ?? 'Choose a machine'}`}
              >
                <Desktop size={16} aria-hidden="true" />
                <span className={target?.here ? '' : 'pv'}>{target?.name ?? 'Choose a machine'}</span>
                <CaretDown size={12} aria-hidden="true" />
              </button>
            ) : (
              <span className="dv-apps-target">
                <Desktop size={16} aria-hidden="true" />
                <span className={target.here ? '' : 'pv'}>{target.name}</span>
              </span>
            )}
            {picker === 'machine' && (
              <PickerMenu
                label="Machine"
                hideSearch={targets.length < 6}
                items={targets.map((entry) => ({
                  ...entry,
                  id: entry.id ?? 'here',
                  detail: entry.online ? undefined : 'Offline',
                  veiled: !entry.here,
                }))}
                selectedId={deviceId ?? 'here'}
                onChoose={(id) => chooseMachine(id === 'here' ? null : id)}
                onClose={dismissPicker}
              />
            )}
          </div>
          {online && checkAppUpdates && (!showModels || besideModels) && (
            <div className="dv-apps-head-check">
              <button
                type="button"
                className="dv-act dv-apps-check-btn"
                title="Check for updates"
                disabled={checkingUpdates || installBlocked}
                onClick={checkAllUpdates}
              >
                <ArrowsClockwise size={14} className={checkingUpdates ? 'dv-spin' : undefined} />
                <span role="status">{checkingUpdates ? 'Checking…' : updateCheckNote?.label ?? 'Check for updates'}</span>
              </button>
            </div>
          )}
          {!embedded && !screen && (
            <button
              type="button"
              className="dv-modal-close"
              disabled={!canClose}
              onClick={onClose}
              title={canClose ? 'Close' : 'An install or update is still running'}
              aria-label={`Close ${PAGES[tab]}`}
            >
              <X size={14} weight="bold" />
            </button>
          )}
        </div>}

        {!showModels && updateCheckNote?.error && <p className="dv-apps-check-note" role="alert">{updateCheckNote.error}</p>}
        {!target || !online || (current?.error && !showModels) ? (
          <div className="dv-apps-message">
            <p role={current?.error ? 'alert' : 'status'}>
              {pending ? 'Finding your machines…' : current?.error ?? (target ? 'This machine is offline.' : 'This machine is unavailable.')}
            </p>
            {!pending && (target || targets.length === 0) && (
              <button type="button" className="dv-act" onClick={() => {
                if (online) setRevision((n) => n + 1)
                else refreshCloud?.().catch(() => {})
              }}>Retry</button>
            )}
          </div>
        ) : showModels && !besideModels ? (
          <div className="mdl-panel">{modelsManager({ connectAtOnce, onConnectSeen: connectSeen, openAt: initialConnection })}</div>
        ) : !current ? (
          <p className="dv-apps-message" role="status">Loading Apps…</p>
        ) : !pane ? (
          <p className="dv-apps-message" role="status">This machine has no Apps to show.</p>
        ) : tiles ? (
          <>
            <AppTiles
              rows={rows}
              selectedId={acpSelected ? '__acp__' : app?.id}
              custom={canManageAcp}
              installing={activeInstall?.busy}
              updating={activeUpdate?.busy}
              apiFor={apiFor}
              deviceId={deviceId}
              revision={accountRevision}
              onChoose={chooseApp}
            />
            {pane}
          </>
        ) : listLayout ? (
          <div className="dv-apps-layout">
            <nav className="dv-apps-nav" aria-label="Apps on this machine">
              {rows.map((row) => {
                const updating = activeUpdate?.busy === row.id || row.updating
                const installing = activeInstall?.busy === row.id
                const status = updating
                  ? 'Updating…'
                  : installing
                    ? 'Installing…'
                    : row.updateAvailable
                      ? 'Update available'
                      : row.statusLabel
                const showStatus = updating || installing || row.updateAvailable || (!row.ready && row.action !== 'accounts')
                return (
                  <button
                    key={row.id}
                    type="button"
                    className="dv-apps-nav-item"
                    aria-current={!showModels && !acpSelected && row.id === app?.id ? 'true' : undefined}
                    onClick={() => chooseApp(row.id)}
                  >
                    <span className="dv-apps-nav-mark" aria-hidden="true"><HarnessMark harness={row.id} size={19} /></span>
                    <span className="dv-apps-nav-copy">
                      <span>{row.name}<BetaTag app={row.id} /></span>
                      {showStatus && <small>{status}</small>}
                    </span>
                  </button>
                )
              })}
              {canManageAcp && (
                <button
                  type="button"
                  className="dv-apps-nav-item"
                  aria-current={!showModels && acpSelected ? 'true' : undefined}
                  onClick={() => chooseApp('__acp__')}
                >
                  <span className="dv-apps-nav-mark" aria-hidden="true"><Plug size={19} /></span>
                  <span className="dv-apps-nav-copy">
                    <span>Add another App</span>
                    <small>Over ACP</small>
                  </span>
                </button>
              )}
              {besideModels && (
                <button type="button" className="dv-apps-nav-item dv-apps-nav-models" aria-current={showModels ? 'true' : undefined} onClick={() => chooseApp(ALL_MODELS)}>
                  <span className="dv-apps-nav-mark" aria-hidden="true"><Cube size={19} /></span>
                  <span className="dv-apps-nav-copy"><span>All models</span></span>
                </button>
              )}
            </nav>
            {showModels ? <div className="mdl-panel">{modelsManager({})}</div> : pane}
          </div>
        ) : pane}
      </div>

      {confirmDialog && (embedded && typeof document !== 'undefined' ? createPortal(confirmDialog, document.body) : confirmDialog)}
      {signInDialog && (embedded && typeof document !== 'undefined' ? createPortal(signInDialog, document.body) : signInDialog)}
    </>
  )
}

function AppStatus({ row, installing, updating, api, blocked, onInstallCodex, onChanged }) {
  const managesAccounts = row.action === 'accounts'
  const status = updating
    ? 'Updating…'
    : installing
      ? 'Installing…'
      : managesAccounts
        ? row.version ? `Version ${row.version}` : 'Installed'
        : row.installed && row.version ? `Version ${row.version}` : row.statusLabel
  // With a button to update, the button says which version is waiting.
  const waiting = !updating && !installing && row.updateAvailable && !row.canUpdate
  if (row.codex && !updating && !installing) {
    return <CodexSource row={row} api={api} blocked={blocked} onInstall={onInstallCodex} onChanged={onChanged} />
  }
  return <p className="dv-apps-status" role="status">{status}{waiting && ` · ${row.latestVersion ?? 'A newer one'} is available`}</p>
}

/** The status line of a Codex that is one of two: its version, and the menu
    that changes over to the other. */
function CodexSource({ row, api, blocked, onInstall, onChanged }) {
  const { codex } = row
  const picker = useAnchoredPicker('codex-source')
  // What was just chosen, until the App's row says the same.
  const [wanted, setWanted] = useState(null)
  const [error, setError] = useState(null)
  const switching = wanted !== null && wanted !== codex.chosen
  const choose = async (kind) => {
    picker.close()
    setError(null)
    if (kind === codex.chosen && kind === codex.inUse) return
    if (codex.items.find((item) => item.id === kind)?.missing) { onInstall(); return }
    setWanted(kind)
    try {
      await api.chooseCodex(kind)
    } catch (err) {
      setWanted(null)
      setError(errorCopy(err))
    }
    onChanged()
  }
  const line = row.version ? `Version ${row.version} from the ${codex.source}` : `From the ${codex.source}`
  return (
    <>
      <div className="dv-apps-status" role="status">
        <button
          type="button"
          className="dv-apps-source"
          disabled={blocked}
          {...picker.trigger('codex')}
          // Still there for the keyboard, which came back to it from the menu.
          {...(switching ? { 'aria-disabled': true, onClick: undefined } : null)}
        >
          <span>{switching ? 'Switching…' : line}</span>
          {!switching && <CaretDown size={11} aria-hidden="true" />}
        </button>
      </div>
      {error
        ? <p className="dv-apps-source-error" role="alert">{error}</p>
        : codex.note && !switching && <p className="dv-apps-status">{codex.note}</p>}
      {picker.isOpen('codex') && (
        <PickerMenu
          label="Which Codex to use"
          hideSearch
          items={codex.items}
          groups={null}
          selectedId={codex.inUse}
          onChoose={choose}
          {...picker.menu}
          align="left"
        />
      )}
    </>
  )
}

/** Whether the App suggests the next message in its chats. Kept by RMA on that
    computer, so the App's own settings file stays as it is. */
function SuggestionSetting({ row, api, onSaved }) {
  // What was just chosen, until the App's row says the same.
  const [chosen, setChosen] = useState(null)
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState(null)
  const on = chosen ?? row.suggestions
  const change = async () => {
    setSaving(true)
    setError(null)
    try {
      await api.setHarnessPreferences(row.id, { prompt_suggestions: !on })
      setChosen(!on)
      onSaved?.()
    } catch (err) {
      setError(errorCopy(err))
    } finally {
      setSaving(false)
    }
  }
  return (
    <RowGroup title="Chats">
      <div className="as-row">
        <span className="as-label">
          <span>Suggest your next message</span>
          <small>Uses a little of your plan after each reply.</small>
        </span>
        <Toggle checked={on} pending={saving} label="Suggest your next message" onChange={change} />
      </div>
      {error && <p className="dv-as-error-line" role="alert">{error}</p>}
    </RowGroup>
  )
}

function AppDetails({
  row, installBlocked, installError, updating, updateError, updateBlocked, onInstall, onUpdate, onSignIn, onSaved, deviceId, apiFor, machineName,
  keysHere, here, methods, harnesses, web = false, accountRevision, onOpenServer, loadModels, saveSlot, onPageChange,
}) {
  const { connectionsState, refreshConnections, applyConnection } = useConsole()
  // The page of the App's own settings that is open, with the rest put away.
  const [page, setPage] = useState(null)
  const managesAccounts = row.action === 'accounts'
  const showUsage = USAGE_APPS.includes(row.id) && (managesAccounts || (row.ready && !row.usingApiKey))
  const usage = useAppUsage(apiFor, deviceId, { enabled: showUsage, revision: accountRevision, keep: true })
  const installable = row.action === 'install' || row.action === 'install-runtime'
  const note = row.detailKind === 'note' ? row.detail : null
  const probe = row.detailKind === 'mono' ? row.detail : null
  // Why the installed version cannot have accounts, in the machine's own words.
  const noAccounts = row.installed && !managesAccounts ? row.accounts?.reason : null
  const providerSetup = <>To connect or change providers, open Kilo Code in a terminal on this machine and run <code>/connect</code>. RMA uses that setup.</>
  const openPage = (id) => {
    setPage(id)
    onPageChange()
  }

  // ---- the servers it can run on ----
  const connectable = Boolean(row.installed) && CONNECTABLE_APPS.has(row.id)
  const { connections, chatgptSharing } = connectionsState(deviceId)
  useEffect(() => {
    if (connectable) refreshConnections(deviceId).catch(() => {})
  }, [connectable, deviceId, refreshConnections, accountRevision])
  const apps = useMemo(() => harnesses?.map((entry) => ({ id: entry.id, name: entry.name ?? entry.id, installed: entry.available === true })) ?? null, [harnesses])
  const servers = connectable ? serverRows(connections, row, { apps, chatgptSharing }) : []
  const [addingServer, setAddingServer] = useState(false)
  const [said, setSaid] = useState(null)
  const pageRef = useRef(null)
  // The keyboard goes on from the line a new server makes, once it is there.
  const added = useRef(null)
  useEffect(() => {
    const line = added.current && !addingServer && pageRef.current?.querySelector(`[data-server="${CSS.escape(added.current)}"]`)
    if (!line) return
    added.current = null
    if (document.activeElement === document.body) line.focus()
  })
  const serverAdded = async (connection) => {
    setAddingServer(false)
    setSaid(null)
    applyConnection(deviceId, connection)
    added.current = connection.id
    try {
      const use = connection.apps?.[row.id]
      if (use && !use.enabled && use.state !== 'unsupported') {
        const saved = await apiFor(deviceId).updateConnection(connection.id, { apps: { [row.id]: { enabled: true } } })
        if (saved?.id) applyConnection(deviceId, saved)
      } else if (use?.state === 'unsupported') setSaid(`${connection.name} was added, but ${row.name} can’t use it.`)
    } catch (err) {
      setSaid(`${connection.name} was added, but not turned on in ${row.name}. ${errorCopy(err)}`)
    }
    refreshConnections(deviceId).catch(() => {})
  }

  // ---- the providers in its own files, for the Apps that keep them there ----
  const [providerSlot, setProviderSlot] = useState(null)
  const [providerCount, setProviderCount] = useState(null)
  const addProvider = useRef(null)
  const canAddServer = connectable && here
  const providers = row.nativeSettings ? {
    count: providerCount,
    items: providerCount === null ? [] : addChoices(row.id, { signIn: Boolean(row.installed), find: canAddServer }),
    add: (id) => addProvider.current?.(id),
    place: setProviderSlot,
  } : null
  const providerList = {
    slot: providerSlot,
    onCount: setProviderCount,
    add: addProvider,
    focusAdd: () => pageRef.current?.querySelector('.dv-apps-account-head > .dv-act')?.focus(),
  }

  return (
    <div className="dv-apps-detail" ref={pageRef}>
      <div hidden={Boolean(page)}>
      {updateError && row.installed && (
        <div className="dv-error dv-hm-error" role="alert"><pre>{updateError}</pre></div>
      )}
      {row.installed ? <>
        <AppAccounts row={row} deviceId={deviceId} apiFor={apiFor} onSignIn={onSignIn} revision={accountRevision} usage={showUsage ? usage : null}
          keysHere={keysHere} machineName={machineName} here={here} methods={methods}
          servers={servers} onOpenServer={onOpenServer} onAddServer={canAddServer ? () => setAddingServer(true) : null} providers={providers} onChecked={onSaved} />
        {said && <p className="dv-apps-account-help" role="status">{said}</p>}
        {note && <p className="dv-apps-account-help">{note}</p>}
        {noAccounts && <p className="dv-apps-account-help">{noAccounts}</p>}
        {row.terminalSetup && <p className="dv-apps-account-help">
          Run <code>{row.terminalSetup}</code> in a terminal on this machine to set up the App or sign in. RMA uses that setup.
        </p>}
        {row.providerSetup && <p className="dv-apps-account-help">{providerSetup}</p>}
      </> : (
        <div className="dv-apps-overview">
          {note && <p>{note}</p>}
          {installError && (installable || row.codex) && (
            <div className="dv-error dv-hm-error" role="alert"><pre>{installError}</pre></div>
          )}
          {installable && (
            <button type="button" className="dv-act dv-apps-primary" disabled={installBlocked} onClick={onInstall}>
              <DownloadSimple size={15} />Install {row.name}
            </button>
          )}
        </div>
      )}
      {row.suggestions != null && <SuggestionSetting key={`${deviceId}:${row.id}`} row={row} api={apiFor(deviceId)} onSaved={onSaved} />}
      </div>
      {addingServer && createPortal(
        <ConnectModels
          api={apiFor(deviceId)}
          deviceId={deviceId}
          machineName={machineName}
          serverOnly
          connections={connections}
          web={web}
          refreshConnections={refreshConnections}
          onSaved={serverAdded}
          onClose={() => setAddingServer(false)}
        />,
        pageRef.current?.closest('.dv-modal-backdrop') ?? document.body,
      )}
      {row.nativeSettings && (
        <AppSettingsPanel
          api={apiFor(deviceId)}
          appId={row.id}
          appName={row.name}
          installed={Boolean(row.installed)}
          page={page}
          onPage={openPage}
          saveSlot={saveSlot}
          loadModels={loadModels}
          providers={providerList}
          onSignIn={() => onSignIn(null)}
          onSaved={onSaved}
          authRevision={accountRevision}
        />
      )}
      <div hidden={Boolean(page)}>
      {(probe || row.installCommand || row.updateCommand || row.caps) && (
        <details className="dv-install-more">
          <summary><CaretRight size={12} aria-hidden="true" />{row.installCommand ? 'Show the command' : 'App details'}</summary>
          {probe && probe !== row.version && <code className="dv-apps-code pv">{probe}</code>}
          {row.installCommand && <code className="dv-apps-code">{row.installCommand}</code>}
          {row.installed && row.updateCommand && <code className="dv-apps-code">Update: {row.updateCommand}</code>}
          {row.canUpdate && !row.updateAvailable && (
            <button type="button" className="dv-act" disabled={updateBlocked || updating} onClick={onUpdate}>{updating ? 'Updating…' : 'Run the update anyway'}</button>
          )}
          {row.caps && (
            <div className="dv-hm-caps">
              {row.caps.map((cap) => (
                <span
                  key={cap.key}
                  className={`dv-hm-cap${cap.on ? '' : ' off'}`}
                  title={`${row.name} ${cap.on ? 'honors' : 'does not honor'} ${cap.label.toLowerCase()}`}
                >{cap.label}</span>
              ))}
            </div>
          )}
        </details>
      )}
      {/* Last, so that nothing moves when the machine has some. */}
      {!managesAccounts && row.accounts?.check !== 'pending' && <KeptAccounts row={row} deviceId={deviceId} apiFor={apiFor} revision={accountRevision} />}
      </div>
    </div>
  )
}

function RuntimeConfirm({ name, machineName, onCancel, onConfirm }) {
  const panelRef = useRef(null)
  useBack(true, onCancel)
  useDialog(panelRef, onCancel)
  return (
    <div className="dv-modal-backdrop dv-hm-stack" onMouseDown={(e) => {
      if (e.target === e.currentTarget) onCancel()
    }}>
      <div className="dv-modal dv-hm-confirm" ref={panelRef} tabIndex={-1} role="dialog" aria-modal="true" aria-label={`Install ${name}`}>
        <div className="dv-modal-head">
          <h2 className="dv-modal-title">Install {name}</h2>
          <button type="button" className="dv-modal-close" onClick={onCancel} title="Close">
            <X size={14} weight="bold" />
          </button>
        </div>
        <p className="dv-modal-hint">
          {name} needs Node.js 22. RMA will install both on <span className="pv">{machineName}</span>.
        </p>
        <div className="dv-actions">
          <button type="button" className="dv-act" autoFocus onClick={onCancel}>Cancel</button>
          <button type="button" className="dv-act primary" onClick={onConfirm}>Install {name}</button>
        </div>
      </div>
    </div>
  )
}

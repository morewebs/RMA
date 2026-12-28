import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { ArrowsClockwise, CaretDown, CaretLeft, CaretRight, Desktop, DownloadSimple, Plug, SignIn, X } from '@phosphor-icons/react'
import { usePhoneLayout } from './phone-layout.js'
import { useConsole } from './state/console.jsx'
import { HarnessMark } from './brand-marks.jsx'
import { appsInventoryFor, harnessRows, selectedApp } from './harness-manager.js'
import { keysStayHere } from './app-accounts.js'
import { machinePickerItems } from './cloud.js'
import { isMobile } from './platform.js'
import BetaTag from './BetaTag.jsx'
import { appTag } from './harness-names.js'
import PickerMenu from './PickerMenu.jsx'
import SignInModal from './SignInModal.jsx'
import AppAccounts, { KeptAccounts } from './AppAccounts.jsx'
import AppTiles from './AppTiles.jsx'
import { ManagerUsage, UsagePlan, UsageRefresh, useAppUsage } from './UsageDetails.jsx'
import { accountUsage, USAGE_APPS } from './app-usage.js'
import AppSettingsPanel from './AppSettingsPanel.jsx'
import { LinkRow, RowGroup } from './AppSettingRows.jsx'
import Toggle from './Toggle.jsx'
import AcpManagerSection from './AcpManagerSection.jsx'
import ModelsManager from './models/ModelsManager.jsx'
import { CONNECTABLE_APPS } from './models/connections.js'
import './devices.css'
import './apps-manager.css'
import { useBack } from './use-back.js'
import { useDialog } from './dialog-focus.js'
import { errorCopy } from './error-copy.js'

// The window shows one of these. Apps can lead to Models and back.
const PAGES = { apps: 'Apps', models: 'Models' }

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
  onOpenModels = null,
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
  const openModels = embedded ? onOpenModels : () => setTab('models')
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
    setDeviceId(id)
    dismissPicker()
    setConfirming(null)
    setUpdateCheckNote(null)
  }

  const chooseApp = (id) => {
    setAppId(id)
    dismissPicker()
  }
  const togglePicker = (name) => setPicker((open) => open === name ? null : name)
  const beginSignIn = (harnessId, account = null, { newAccount } = {}) => {
    setSignInFor({ harnessId, account, newAccount, deviceId, machineName: target?.name })
  }
  const confirmRow = rows.find((row) => row.id === confirming)
  const pending = !target && !devicesAnswered
  const rootProps = embedded
    ? { role: 'region' }
    : { tabIndex: -1, role: 'dialog', 'aria-modal': 'true' }
  // The Apps window lists Apps beside the details. Settings > Apps and phone
  // screens choose the App from the dropdown in the details header instead.
  const listLayout = !embedded && !screen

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
            row={app}
            installing={activeInstall?.busy === app.id || app.installing}
            updating={activeUpdate?.busy === app.id || app.updating}
          />}
        </div>
        {app?.installed && app.canUpdate && (
          <div className="dv-apps-app-actions">
            <button
              type="button"
              className={`dv-act${app.updateAvailable ? ' dv-apps-primary' : ''}`}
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
            ]}
            selectedId={acpSelected ? '__acp__' : app.id}
            hideSearch={rows.length < 9}
            renderIcon={(row) => row.id === '__acp__' ? <Plug size={16} aria-hidden="true" /> : <HarnessMark harness={row.id} size={16} />}
            onChoose={chooseApp}
            onClose={dismissPicker}
          />
        )}
      </div>
      <div className="dv-apps-pane-scroll" ref={appPane}>
        {acpSelected ? <AcpManagerSection deviceId={deviceId} /> : <AppDetails
          key={scope}
          row={app}
          listLayout={listLayout}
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
          keysHere={keysStayHere({ web, phone: isMobile, deviceId, thisDevice })}
          accountRevision={accountRevision}
          onOpenModels={openModels}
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
          {!embedded && !screen && backToApps && (
            <button type="button" className="dv-modal-close mdl-back" onClick={() => setTab('apps')} aria-label="Back to Apps" title="Back to Apps">
              <CaretLeft size={16} />
            </button>
          )}
          {!embedded && !screen && <h2 className="dv-modal-title">{PAGES[tab]}</h2>}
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
          {online && checkAppUpdates && !showModels && (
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
        ) : showModels ? (
          <div className="mdl-panel">
            <ModelsManager
              key={deviceId ?? 'here'}
              voice={initialTab === 'voice'}
              part={null}
              onUseModel={onUseModel}
              deviceId={deviceId}
              machineName={target.name}
              harnesses={current?.view?.harnesses ?? null}
              appsError={current?.view ? null : current?.error ?? null}
              onRetryApps={() => { setInventory(null); setRevision((n) => n + 1) }}
              web={web}
              connectAtOnce={connectAtOnce}
              onConnectSeen={connectSeen}
              onConnected={onConnected}
              openAt={initialConnection}
            />
          </div>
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
                    aria-current={!acpSelected && row.id === app?.id ? 'true' : undefined}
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
                  aria-current={acpSelected ? 'true' : undefined}
                  onClick={() => chooseApp('__acp__')}
                >
                  <span className="dv-apps-nav-mark" aria-hidden="true"><Plug size={19} /></span>
                  <span className="dv-apps-nav-copy">
                    <span>Add another App</span>
                    <small>Over ACP</small>
                  </span>
                </button>
              )}
            </nav>
            {pane}
          </div>
        ) : pane}
      </div>

      {confirmDialog && (embedded && typeof document !== 'undefined' ? createPortal(confirmDialog, document.body) : confirmDialog)}
      {signInDialog && (embedded && typeof document !== 'undefined' ? createPortal(signInDialog, document.body) : signInDialog)}
    </>
  )
}

function AppStatus({ row, installing, updating }) {
  const managesAccounts = row.action === 'accounts'
  const status = updating
    ? 'Updating…'
    : installing
      ? 'Installing…'
      : managesAccounts
        ? 'Installed'
        : row.defaultSignin ?? row.statusLabel
  return <p className="dv-apps-status" role="status">{status}</p>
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

function AppDetails({ row, listLayout, installBlocked, installError, updating, updateError, onInstall, onSignIn, onSaved, deviceId, apiFor, machineName, keysHere, accountRevision, onOpenModels, loadModels, saveSlot, onPageChange }) {
  // The page of the App's own settings that is open, with the rest put away.
  const [page, setPage] = useState(null)
  const managesAccounts = row.action === 'accounts'
  const showUsage = USAGE_APPS.includes(row.id) && (managesAccounts || (row.ready && !row.usingApiKey))
  const usage = useAppUsage(apiFor, deviceId, { enabled: showUsage, revision: accountRevision })
  const installable = row.action === 'install' || row.action === 'install-runtime'
  const signIn = !managesAccounts && (row.canSignIn || (row.chatGptSignIn && row.installed && row.usingApiKey))
  const note = row.detailKind === 'note' ? row.detail : null
  const probe = row.detailKind === 'mono' ? row.detail : null
  const version = row.installed && row.version
  const showUpdateNotice = Boolean(row.installed && row.updateAvailable && !updating)
  const explainSingleAccount = !showUsage && !row.nativeSettings && row.installed && !row.providerSetup && !note && !signIn
  // Why the installed version cannot have accounts, in the machine's own words.
  const noAccounts = row.installed && !managesAccounts ? row.accounts?.reason : null
  const showOverview = Boolean(note || installable || signIn || row.providerSetup || explainSingleAccount || noAccounts)
  const providerSetup = <>To connect or change providers, open Kilo Code in a terminal on this machine and run <code>/connect</code>. RMA uses that setup.</>
  const openPage = (id) => {
    setPage(id)
    onPageChange()
  }
  const modelsLink = row.installed && onOpenModels && CONNECTABLE_APPS.has(row.id)
  return (
    <div className="dv-apps-detail">
      <div hidden={Boolean(page)}>
      {showUpdateNotice && (
        <div className="dv-apps-update-banner" role="status">
          <ArrowsClockwise size={14} aria-hidden="true" />
          <span>
            {row.version && row.latestVersion
              ? `Version ${row.version} -> ${row.latestVersion} is available.`
              : row.latestVersion
                ? `Update to ${row.latestVersion} is available.`
                : 'A newer version is available.'}
          </span>
        </div>
      )}
      {updateError && row.installed && (
        <div className="dv-error dv-hm-error" role="alert"><pre>{updateError}</pre></div>
      )}
      {managesAccounts ? <>
        <AppAccounts row={row} deviceId={deviceId} apiFor={apiFor} onSignIn={onSignIn} revision={accountRevision} usage={showUsage ? usage : null} helpFirst={listLayout}
          keysHere={keysHere} machineName={machineName} />
        {note && <p className="dv-apps-account-help">{note}</p>}
        {row.providerSetup && <p className="dv-apps-account-help">{providerSetup}</p>}
      </> : showOverview ? (
        <div className="dv-apps-overview">
          {note && <p>{note}</p>}
          {installError && installable && (
            <div className="dv-error dv-hm-error" role="alert"><pre>{installError}</pre></div>
          )}
          {installable && (
            <button type="button" className="dv-act dv-apps-primary" disabled={installBlocked} onClick={onInstall}>
              <DownloadSimple size={15} />Install {row.name}
            </button>
          )}
          {signIn && (
            <button type="button" className="dv-act dv-apps-primary" onClick={() => onSignIn(null)}>
              <SignIn size={15} />{row.chatGptSignIn ? 'Sign in with ChatGPT' : `Sign in to ${row.name}`}
            </button>
          )}
          {row.providerSetup && (
            <p>{providerSetup}</p>
          )}
          {(noAccounts || explainSingleAccount) && <p>{noAccounts ?? 'This App can’t use added accounts on this machine.'}</p>}
        </div>
      ) : null}
      {!managesAccounts && showUsage && (
        <section className="dv-apps-usage" aria-label={`${row.name} usage`}>
          <div className="dv-apps-account-head">
            <h4>Usage</h4>
            <UsagePlan account={accountUsage(usage.accounts, row.id)} />
            <UsageRefresh usage={usage} app={row.id} className="dv-apps-icon-button" />
          </div>
          <ManagerUsage usage={usage} app={row.id} />
        </section>
      )}
      {row.suggestions != null && <SuggestionSetting key={`${deviceId}:${row.id}`} row={row} api={apiFor(deviceId)} onSaved={onSaved} />}
      {modelsLink && !row.nativeSettings && (
        <RowGroup title="Models">
          <LinkRow label={row.id === 'codex' ? 'Use a ChatGPT plan or your own server' : 'Use your own server'} onOpen={onOpenModels} />
        </RowGroup>
      )}
      </div>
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
          onOpenModels={modelsLink ? onOpenModels : null}
          onSignIn={() => onSignIn(null)}
          onSaved={onSaved}
          authRevision={accountRevision}
        />
      )}
      <div hidden={Boolean(page)}>
      {(version || probe || row.installCommand || row.updateCommand || row.caps) && (
        <details className="dv-install-more">
          <summary><CaretRight size={12} aria-hidden="true" />{row.installCommand ? 'Show the command' : 'App details'}</summary>
          {version && <div className="dv-apps-version">Version: {version}</div>}
          {probe && probe !== version && <code className="dv-apps-code pv">{probe}</code>}
          {row.installCommand && <code className="dv-apps-code">{row.installCommand}</code>}
          {row.installed && row.updateCommand && <code className="dv-apps-code">Update: {row.updateCommand}</code>}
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
      {!managesAccounts && <KeptAccounts row={row} deviceId={deviceId} apiFor={apiFor} revision={accountRevision} />}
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

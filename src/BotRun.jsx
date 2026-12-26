// The App, the model, the effort and the permission of a bot, wherever they
// are chosen: the create screen, the bot's panel, and the composer of a
// conversation that has no message yet. The pickers are the chat composer's own.

import { useEffect, useMemo, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { CaretDown } from '@phosphor-icons/react'
import AddModels from './models/AddModels.jsx'
import ComposerOptions from './ComposerOptions.jsx'
import { EffortLabel, EffortSlider, effortLabel } from './EffortPicker.jsx'
import HarnessManagerModal from './HarnessManagerModal.jsx'
import ModelPicker from './models/ModelPicker.jsx'
import PermissionIcon, { permissionPickerIcon } from './PermissionIcon.jsx'
import PickerMenu from './PickerMenu.jsx'
import SignInModal from './SignInModal.jsx'
import { HarnessMark } from './brand-marks.jsx'
import { BORROWED_MODELS, accountModels, accountSupport, pickedAccountId } from './app-accounts.js'
import { PERMISSION_MODES, permissionModeLabel } from './bots.js'
import { FIX_WORDS, appChoices, appTrouble, effortsOf, pickAccount, pickApp, pickModel } from './bot-run.js'
import { readCatalog } from './catalog-read.js'
import { deviceName } from './cloud.js'
import { appTag, harnessLabel } from './harness-names.js'
import { BOT_PERMISSIONS, rememberPermission } from './last-permission.js'
import { modelDisplayName, ownModelRows } from './model-display.js'
import { connectedModelName, connectionOf, defaultConnection, takesConnections } from './models/model-sections.js'
import { openingModel, voiceOnly } from './models/connections.js'
import { hasTauri, isMobile } from './platform.js'
import { useConsole } from './state/console.jsx'
import { useSavedAccountChoice } from './use-app-accounts.js'

const NO_ROWS = []
const NO_CATALOG = { key: null, models: NO_ROWS, borrowed: false }
const isWeb = () => Boolean(globalThis.window?.__OPENREMOTE_WEB__)

/// Everything the controls below show about one run (`value`, with the bot's
/// own field names) on one machine.
export function useBotRun(value, machine = null) {
  const consoleState = useConsole() ?? {}
  const { capabilities, modelsFor, connectionsFor, connectionsState, apiFor, connection, devices, thisDevice } = consoleState
  const apps = capabilities?.harnesses ?? NO_ROWS
  const appId = value.harness_id ?? null
  const app = apps.find((each) => each.id === appId) ?? null
  const appName = harnessLabel(app ?? appId) ?? 'App'
  const accountId = value.app_account_id ?? null
  const remote = Boolean(machine) && machine !== thisDevice
  const where = remote ? deviceName(devices, machine) : 'this computer'
  const accounts = useSavedAccountChoice({ apiFor, capabilities, appId, savedId: accountId, planHere: hasTauri && !isMobile && !isWeb() })
  const plan = accounts?.selected.plan === true
  const lists = accountSupport(app).models
  const key = `${machine ?? ''}\n${appId}\n${accountId ?? ''}`
  const [catalog, setCatalog] = useState(NO_CATALOG)
  const [round, setRound] = useState(0)

  useEffect(() => {
    if (!appId || !modelsFor || !app?.available) return undefined
    return readCatalog(
      () => accountModels({
        accountId, support: { models: lists }, plan,
        own: () => apiFor(machine).appAccountModels(appId, accountId),
        existing: () => modelsFor(appId, machine),
      }),
      { onList: (list) => setCatalog({ key, models: list.models ?? NO_ROWS, borrowed: list.borrowed === true }) },
    )
    // The list also follows the connection, and a sign-in made from here.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key, lists, plan, app?.available, app?.signed_in, modelsFor, connection?.state, round])
  useEffect(() => {
    if (accountId || connection?.state !== 'connected') return
    connectionsFor?.(machine)?.catch(() => {})
  }, [accountId, connection?.state, connectionsFor, machine])

  const models = catalog.key === key ? catalog.models : NO_ROWS
  const kept = accountId ? null : connectionsState?.(machine) ?? null
  const connections = takesConnections(appId, kept?.connections) ? kept.connections : null
  // Without a choice the App starts on its own default, or on the source the
  // person made the default for it: its name shows either way.
  const byDefault = value.default_model_connection_id == null && !value.model ? defaultConnection({ app: appId, connections }) : null
  const source = connectionOf(value.default_model_connection_id) ?? byDefault?.source ?? null
  const ownDefault = (accountId ? null : app?.default_model) ?? models.find((row) => row.is_default)?.model ?? null
  const word = value.model ?? (source ? byDefault?.model ?? null : ownDefault)
  const modelName = source
    ? connectedModelName(connections, source, word) ?? connections?.find((entry) => entry.id === source)?.name ?? null
    : word ? modelDisplayName(models, word, appId) : null
  const efforts = source ? NO_ROWS : effortsOf(models, value.model, ownDefault)

  return {
    apps, app, appId, appName, machine, remote, where, accounts, models, connections, source, word,
    sharing: kept?.chatgptSharing ?? null,
    modelName: modelName ?? 'Default model',
    borrowed: catalog.key === key && catalog.borrowed,
    efforts,
    effort: efforts.includes(value.effort) ? value.effort : null,
    trouble: capabilities ? appTrouble(app, { name: appName, where, accountId, source: value.default_model_connection_id }) : null,
    reread: () => setRound((n) => n + 1),
  }
}

/// `look` is `fields` (a form, a panel) or `composer` (the row under a
/// message). `named` spells the App's name beside its mark there. `openRef`
/// opens a picker from elsewhere in the same message box, by its name.
export function BotRunPickers({ run, value, onChange, look = 'fields', named = true, disabled = false, openRef = null }) {
  const [picker, setPicker] = useState(null)
  const [adding, setAdding] = useState(false)
  const [managing, setManaging] = useState(false)
  const web = isWeb()
  const composer = look === 'composer'
  const optionsRef = useRef(null)
  const rowRef = useRef(null)
  const permission = value.permission_mode ?? BOT_PERMISSIONS.default_permission
  const permissionName = permissionModeLabel(permission)
  // The bot keeps it, and the next new chat, bot or automation starts with it.
  const pickPermission = (id) => {
    rememberPermission(BOT_PERMISSIONS.id, id, BOT_PERMISSIONS.permission_modes)
    choose({ permission_mode: id })
  }
  const place = composer ? 'above' : 'below'
  const choices = useMemo(() => appChoices(run.apps), [run.apps])
  const close = () => setPicker(null)
  const toggle = (kind) => (event) => setPicker(picker?.kind === kind ? null : { kind, opener: event.currentTarget })
  const choose = (patch) => { close(); onChange(patch) }
  const chooseModel = (pick) => choose(pickModel(pick, { effort: value.effort, models: run.models }))
  const button = composer ? 'nc-meta nc-meta--picker' : 'bp-pick'
  const caret = !composer && <CaretDown size={12} aria-hidden="true" />
  const opened = (kind) => picker?.kind === kind

  const appButton = (
    <button type="button" className={composer ? 'nc-meta nc-run-app' : button} data-picker={composer ? 'harness' : 'bot-app'} disabled={disabled}
      aria-haspopup="listbox" aria-expanded={opened('app')} aria-label={`App: ${run.appName}`} title={composer ? 'App' : undefined} onClick={toggle('app')}>
      {run.appId && <HarnessMark harness={run.appId} size={16} />}
      {named ? <span className={composer ? 'nc-app-name' : 'bp-pick-label'}>{run.appName}</span> : <CaretDown className="nc-picker-caret" size={11} aria-hidden="true" />}
      {caret}
    </button>
  )
  const modelButton = (
    <button type="button" className={button} data-picker={composer ? 'model' : 'bot-model'} disabled={disabled || !run.app?.available}
      aria-haspopup="listbox" aria-expanded={opened('model')} aria-label={`Model: ${run.modelName}`} title={composer ? 'Model' : undefined} onClick={toggle('model')}>
      {composer ? <span className="nc-picker-value"><span className="nc-control-label">{run.modelName}</span></span> : <span className="bp-pick-label">{run.modelName}</span>}
      {caret}
    </button>
  )
  const effortButton = run.efforts.length > 0 && (named || !composer) && (
    <button type="button" className={`${button}${composer ? '' : ' bp-pick--effort'}`} data-picker={composer ? 'effort' : 'bot-effort'} disabled={disabled}
      aria-haspopup="dialog" aria-expanded={opened('effort')} aria-label={`Effort: ${effortLabel(run.effort)}`} title={composer ? 'Effort' : undefined} onClick={toggle('effort')}>
      {composer ? <span className="nc-picker-value"><EffortLabel text={effortLabel(run.effort)} /></span> : <EffortLabel text={effortLabel(run.effort)} />}
      {caret}
    </button>
  )
  const permissionButton = (named || !composer) && (
    <button type="button" className={button} data-picker={composer ? 'permission' : 'bot-permission'} disabled={disabled} data-permission={permission}
      aria-haspopup="listbox" aria-expanded={opened('permission')} aria-label={`Permission: ${permissionName}`} title={composer ? 'Permission' : undefined} onClick={toggle('permission')}>
      {composer ? <span className="nc-picker-value"><PermissionIcon mode={permission} /><span className="nc-control-label">{permissionName}</span></span>
        : <><PermissionIcon mode={permission} /><span className="bp-pick-label">{permissionName}</span></>}
      {caret}
    </button>
  )
  // A narrow composer keeps these behind Chat options, as a chat's does.
  const fromOptions = (kind) => () => setPicker({ kind, opener: optionsRef.current?.querySelector('.nc-compact-options') })
  if (openRef) {
    openRef.current = (kind) => {
      const opener = rowRef.current?.querySelector(`[data-picker='${kind}']`)
      if (opener) setPicker({ kind, opener })
      else fromOptions(kind)()
    }
  }
  const folded = composer && !named && [
    ...(run.efforts.length > 0 ? [{ label: 'Effort', hint: effortLabel(run.effort), onSelect: fromOptions('effort') }] : []),
    { label: 'Permission', hint: permissionName, onSelect: fromOptions('permission') },
  ]

  return (
    <>
      {composer ? <>
        <div className="nc-pickers" ref={rowRef}>{appButton}{modelButton}{effortButton}{permissionButton}</div>
        {folded && <span className="bp-options" ref={optionsRef}><ComposerOptions items={folded}
          label={`Chat options: ${folded.map((item) => `${item.label} ${item.hint}`).join(', ')}`} title={folded.map((item) => item.label).join(' and ')} /></span>}
      </> : (
        <div className="bp-run">
          <div className="bp-run-field"><span>App</span>{appButton}</div>
          <div className="bp-run-field"><span>Model</span><div className="bp-run-model">{modelButton}{effortButton}</div></div>
          <div className="bp-run-field"><span>Permission</span>{permissionButton}</div>
          {/* Last, so its arrival moves none of the choices above it. */}
          {run.accounts && run.accounts.items.length > 1 && (
            <div className="bp-run-field">
              <span>Account</span>
              <button type="button" className={button} data-picker="bot-account" disabled={disabled} aria-haspopup="listbox" aria-expanded={opened('account')}
                aria-label={`Account: ${run.accounts.selected.name}`} onClick={toggle('account')}>
                <span className={`bp-pick-label${run.accounts.selected.veiled ? ' pv' : ''}`}>{run.accounts.selected.name}</span>{caret}
              </button>
            </div>
          )}
          {run.accounts?.problem && <p className="bp-run-note" role="status">{run.accounts.problem}</p>}
        </div>
      )}
      {opened('app') && (
        <PickerMenu label="App" portal place={place} searchPlaceholder="Search apps" hideSearch={choices.length < 8} opener={picker.opener}
          selectedId={run.appId} groups={null} onClose={close}
          items={choices.map(({ app, note }) => ({ id: app.id, name: harnessLabel(app), tag: note ?? appTag(app.id) }))}
          renderIcon={(item) => <HarnessMark harness={item.id} size={16} />}
          onChoose={(id) => (id === run.appId ? close() : choose(pickApp(id)))}
          footer={<button type="button" onClick={() => { close(); setManaging(true) }}>Manage apps…</button>} />
      )}
      {opened('account') && (
        <PickerMenu label={`${run.appName} account`} portal hideSearch opener={picker.opener} items={run.accounts.items} selectedId={run.accounts.selected.id}
          onChoose={(id) => choose(pickAccount(pickedAccountId(id)))} onClose={close} />
      )}
      {opened('model') && (
        <ModelPicker app={run.appId} appName={run.appName} appModels={ownModelRows(run.models, run.appId)} connections={run.connections} sharing={run.sharing}
          selected={{ model: value.model ?? run.word, source: value.default_model_connection_id ?? run.source }} canConnect={!web && !run.remote}
          emptyLine={`Add models on ${run.where}`} note={run.borrowed ? BORROWED_MODELS : null}
          onPick={chooseModel} onConnect={() => { close(); setAdding(true) }} onClose={close} place={place} opener={picker.opener} />
      )}
      {opened('effort') && (
        <EffortSlider tiers={run.efforts} value={run.effort} modelLabel={run.modelName} opener={picker.opener} fast={false} fastSupported={false}
          onEffort={(effort) => onChange({ effort })} onPickModel={null} onClose={close} />
      )}
      {opened('permission') && (
        <PickerMenu label="Permission" portal wide hideSearch place={place} opener={picker.opener} selectedId={permission} groups={null}
          items={PERMISSION_MODES.map((mode) => ({ id: mode.id, name: mode.label, detail: mode.note }))} renderIcon={permissionPickerIcon}
          onChoose={pickPermission} onClose={close} />
      )}
      {adding && createPortal(
        <AddModels web={web} onClose={() => setAdding(false)}
          onAdded={(added) => {
            setAdding(false)
            const model = voiceOnly(added) ? null : openingModel(added)
            if (model) chooseModel({ model, source: added.id })
          }} />, document.body,
      )}
      {managing && <AppsWindow run={run} onClose={() => setManaging(false)} />}
    </>
  )
}

function AppsWindow({ run, onClose }) {
  return createPortal(
    <HarnessManagerModal web={isWeb()} initialDeviceId={run.machine} initialHarnessId={run.appId}
      onClose={() => { run.reread(); onClose() }} />, document.body,
  )
}

/// What stops the App from running this bot, with the one press that fixes it.
/// Its place opens and closes smoothly, so nothing beside it jumps.
export function BotRunNotice({ run, className = '' }) {
  const [fixing, setFixing] = useState(null)
  const { trouble } = run
  const [shown, setShown] = useState(trouble)
  // The words stay while the line closes.
  if (trouble && trouble.text !== shown?.text) setShown(trouble)
  return (
    <div className={`bp-trouble${trouble ? ' is-open' : ''} ${className}`} role="status" inert={!trouble}>
      <div>
        {shown && (
          <p>
            <span>{shown.text}</span>
            <button type="button" className="bp-link" onClick={() => setFixing(shown.fix)}>{FIX_WORDS[shown.fix]}</button>
          </p>
        )}
      </div>
      {fixing === 'sign-in' && createPortal(
        <SignInModal harnessId={run.appId} deviceId={run.machine} signInMethods={run.app?.sign_in_methods} app={run.app} web={isWeb()}
          onDone={() => { setFixing(null); run.reread() }} />, document.body,
      )}
      {(fixing === 'install' || fixing === 'apps') && <AppsWindow run={run} onClose={() => setFixing(null)} />}
    </div>
  )
}

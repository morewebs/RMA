import { useEffect, useState } from 'react'
import { CaretDown, Star } from '@phosphor-icons/react'
import { HarnessMark } from '../brand-marks.jsx'
import { effortLabel } from '../EffortPicker.jsx'
import { NATIVE_SETTINGS_HARNESSES, pickable } from '../harness-manager.js'
import { appTag, harnessLabel } from '../harness-names.js'
import { modelDisplayName, prettyModelName } from '../model-display.js'
import { modelMaker } from '../model-maker.js'
import { ModelMark } from '../model-marks.jsx'
import MotionFold from '../MotionFold.jsx'
import {
  goneWords, loadStart, onStartChanged, resolveStart, startWithLast, startWithSame, startWithSetup,
} from '../new-chat-start.js'
import { movedPermission, rememberPermission, startingPermission } from '../last-permission.js'
import { permissionChoices, permissionModeLabel, resolvePermissionWord } from '../permission-modes.js'
import PermissionIcon, { permissionPickerIcon } from '../PermissionIcon.jsx'
import PickerMenu from '../PickerMenu.jsx'
import { loadPresets, onPresetsChanged, presetSummary } from '../presets.js'
import { projectName } from '../projects.js'
import { Segmented } from '../settings-controls.jsx'
import { useConsole } from '../state/console.jsx'
import { useShell } from './shell.js'

const WAYS = [{ id: 'last', name: 'What I used last' }, { id: 'same', name: 'Always the same' }]
// A New chat page open under Settings follows at once.
const HERE = { reopen: true }

/** What a new chat starts with. A star on a saved setup is the same choice (new-chat-start.js). */
export default function NewChatsStart({ menus }) {
  const { open } = useShell()
  const { connection, capabilities, modelsFor, projects } = useConsole()
  const [start, setStart] = useState(loadStart)
  const [setups, setSetups] = useState(loadPresets)
  useEffect(() => onStartChanged(setStart), [])
  useEffect(() => onPresetsChanged(setSetups), [])

  const available = (capabilities?.harnesses ?? []).filter(pickable)
  const same = start.mode === 'same'
  const setup = setups.find(({ id }) => id === start.setupId) ?? null
  const custom = start.fixed
  const chosen = setup ?? custom
  const app = available.find(({ id }) => id === chosen?.harness) ?? null

  const [catalog, setCatalog] = useState(null)
  useEffect(() => {
    if (!same || !app) return undefined
    let gone = false
    modelsFor(app.id).then((rows) => {
      if (!gone) setCatalog({ app: app.id, rows: Array.isArray(rows) ? rows : [] })
    }).catch(() => { /* The next connection change asks again. */ })
    return () => { gone = true }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [same, app?.id, connection.state])
  const models = catalog?.app === app?.id ? catalog?.rows ?? [] : []

  const { gone } = resolveStart({ start, setups, apps: capabilities ? available : null, models: catalog })
  const goneDetail = same && gone ? goneWords(gone, { apps: available, last: start.last }) : null

  const rowOf = (id) => available.find((row) => row.id === id)
  const own = () => {
    if (custom) return custom
    const used = start.last ?? { harness: available[0]?.id }
    return { ...used, permission: startingPermission(rowOf(used.harness)) }
  }
  const chooseWay = (way) => {
    menus.close()
    if (way === 'last') startWithLast(HERE)
    else startWithSame(own(), HERE)
  }
  const change = (partial) => {
    startWithSame({ ...custom, ...partial }, HERE)
    menus.close()
  }

  const setupName = (row) => row.name ?? harnessLabel(row.harness, available)
  const project = projects?.find(({ id }) => id === setup?.projectId)
  const setupSays = setup && presetSummary(setup, {
    harnessLabel: harnessLabel(setup.harness, available),
    modelLabel: setup.model ? modelDisplayName(models, setup.model, setup.harness) : null,
    permissionLabel: setup.permission ? permissionModeLabel(app?.permission_modes, setup.permission) : null,
    projectLabel: project ? projectName(project) : null,
  })

  // With no model chosen the App's own default answers, and its name is shown.
  const model = models.find((row) => row.model === custom?.model) ?? (custom?.model ? null : models.find((row) => row.is_default)) ?? null
  const modelName = custom?.model ? modelDisplayName(models, custom.model, custom.harness)
    : model ? modelDisplayName(models, model.model, custom?.harness) : 'Model'
  const efforts = custom?.source ? [] : model?.reasoning_efforts ?? []
  const effort = efforts.includes(custom?.effort) ? custom.effort : null
  const permissionWords = app?.permission_modes ?? []
  const standard = resolvePermissionWord(permissionWords, app?.default_permission)
  const permission = resolvePermissionWord(permissionWords, custom?.permission)
  const permissions = permissionChoices(permissionWords, permission ?? standard)

  const pick = (key, label, children) => (
    <button type="button" className="pn-btn stg-model-choice" aria-label={label} {...menus.trigger(key)}>
      {children}
      <CaretDown size={12} aria-hidden="true" />
    </button>
  )

  return (
    <>
      <div className="pn-row" data-stg="startup-new-chats">
        <div>
          <div className="pn-name">New chats start with</div>
          <div className="pn-detail">
            {same ? 'One App, model, effort and permission.' : 'The App, model, effort and permission you chose last.'}
          </div>
        </div>
        <Segmented
          label="New chats start with"
          value={start.mode}
          options={WAYS}
          onChange={chooseWay}
          disabled={!same && !own().harness}
        />
      </div>
      <MotionFold open={same}>
        <div className="stg-fold-body stg-start">
          {setups.length > 0 && (
            <div className="pn-row">
              <div>
                <div className="pn-name">Setup</div>
                <div className="pn-detail">
                  {setup ? goneDetail ?? <span className="pv">{setupSays}</span> : 'One you saved, or your own choice below.'}
                </div>
              </div>
              {pick('start-setup', `Setup: ${setup ? setupName(setup) : 'My own choice'}`, setup
                ? <><Star size={12} weight="fill" aria-hidden="true" /><span className="pv">{setupName(setup)}</span></>
                : 'My own choice')}
              {menus.isOpen('start-setup') && (
                <PickerMenu
                  label="Setup"
                  hideSearch
                  items={[
                    ...setups.map((row) => ({ id: row.id, name: setupName(row), veiled: true, harness: row.harness })),
                    { id: '', name: 'My own choice' },
                  ]}
                  groups={null}
                  selectedId={setup?.id ?? ''}
                  onChoose={(id) => {
                    if (id) startWithSetup(id, HERE)
                    else startWithSame(custom ?? setup, HERE)
                    menus.close()
                  }}
                  {...menus.menu}
                  renderIcon={(item) => item.id && <HarnessMark harness={item.harness} size={14} />}
                />
              )}
            </div>
          )}
          <MotionFold open={!setup}>
            <div className="pn-row stg-start-own">
              <div>
                <div className="pn-name">My own choice</div>
                <div className="pn-detail">{goneDetail ?? 'You can still change it before your first message.'}</div>
              </div>
              <div className="pn-actions">
                {pick('start-app', `App: ${harnessLabel(custom?.harness, available)}`, <>
                  <HarnessMark harness={custom?.harness} size={14} />{harnessLabel(custom?.harness, available)}
                </>)}
                {(models.length > 0 || custom?.model) && pick('start-model', `Model: ${modelName}`, <>
                  {model && <ModelMark maker={modelMaker(custom?.harness, model.model, model.resolved_model)} size={14} />}
                  {modelName}
                </>)}
                {efforts.length > 0 && pick('start-effort', `Effort: ${effort ? effortLabel(effort) : 'not chosen'}`,
                  effort ? effortLabel(effort) : 'Effort')}
                {permissions.length > 0 && pick('start-permission', `Permission: ${permissionModeLabel(permissionWords, permission, standard)}`, (
                  <span className="nc-picker-value">
                    <PermissionIcon mode={permission ?? standard} />{permissionModeLabel(permissionWords, permission, standard)}
                  </span>
                ))}
              </div>
              {menus.isOpen('start-app') && (
                <PickerMenu
                  label="App"
                  searchPlaceholder="Search apps"
                  items={available.map((row) => ({ id: row.id, name: row.name, tag: appTag(row.id) }))}
                  groups={null}
                  selectedId={custom?.harness ?? ''}
                  onChoose={(harness) => {
                    if (harness === custom?.harness) menus.close()
                    // A model and an effort belong to their App. A permission goes along by its meaning.
                    else change({
                      harness, model: null, source: null, effort: null,
                      permission: movedPermission(permission, app, rowOf(harness)),
                    })
                  }}
                  {...menus.menu}
                  renderIcon={(item) => <HarnessMark harness={item.id} size={14} />}
                />
              )}
              {menus.isOpen('start-model') && (
                <PickerMenu
                  label="Model"
                  searchPlaceholder="Search models"
                  compact
                  items={models.map((m) => ({
                    id: m.model,
                    name: prettyModelName(m.display_name ?? m.model, custom?.harness),
                    resolved_model: m.resolved_model,
                  }))}
                  groups={null}
                  selectedId={custom?.source ? '' : model?.model ?? ''}
                  onChoose={(id) => change({ model: id, source: null, effort: null })}
                  {...menus.menu}
                  renderIcon={(m) => <ModelMark maker={modelMaker(custom?.harness, m.id, m.resolved_model)} size={14} />}
                  footer={(
                    <button type="button" onClick={() => {
                      menus.close()
                      if (NATIVE_SETTINGS_HARNESSES.has(custom?.harness)) open('harnesses', `harness-${custom.harness}`)
                      else open('models')
                    }}>
                      Manage models…
                    </button>
                  )}
                />
              )}
              {menus.isOpen('start-effort') && (
                <PickerMenu
                  label="Effort"
                  hideSearch
                  items={efforts.map((id) => ({ id, name: effortLabel(id) }))}
                  groups={null}
                  selectedId={effort ?? ''}
                  // The effort goes with its model, so the shown one is kept too.
                  onChoose={(id) => change({ model: model.model, effort: id })}
                  {...menus.menu}
                />
              )}
              {menus.isOpen('start-permission') && (
                <PickerMenu
                  label="Permission"
                  wide
                  hideSearch
                  items={permissions}
                  groups={null}
                  selectedId={permission ?? standard ?? ''}
                  onChoose={(id) => {
                    rememberPermission(app.id, id, permissionWords)
                    change({ permission: id })
                  }}
                  {...menus.menu}
                  renderIcon={permissionPickerIcon}
                />
              )}
            </div>
          </MotionFold>
        </div>
      </MotionFold>
    </>
  )
}

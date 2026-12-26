// A new bot in one step: a face and a name. Everything else has a default and
// waits under More options, or in the bot's own panel later.

import { useRef, useState } from 'react'
import { CaretDown, SquaresFour, UploadSimple } from '@phosphor-icons/react'
import BotFace from './BotFace.jsx'
import BotFacePicker from './BotFacePicker.jsx'
import PickerMenu from './PickerMenu.jsx'
import { HarnessMark } from './brand-marks.jsx'
import { BOT_FACES, botFace, faceAvatar } from './bot-faces.js'
import { PERMISSION_MODES, createBotFromTemplate, permissionModeLabel, uniqueBotId } from './bots.js'
import { errorCopy } from './error-copy.js'
import { harnessLabel } from './harness-names.js'

export default function BotCreate({ existingIds, apps, defaultAppId, modelsFor, machine = null, phone = false, onCreate, onTemplates, onImport }) {
  const [avatar, setAvatar] = useState(() => faceAvatar(BOT_FACES[existingIds.length % BOT_FACES.length].id))
  const [name, setName] = useState('')
  const [more, setMore] = useState(false)
  const [appId, setAppId] = useState(null)
  const [model, setModel] = useState(null)
  const [models, setModels] = useState(null)
  const [permission, setPermission] = useState('ask_for_approval')
  const [picker, setPicker] = useState(null)
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState(null)
  const nameRef = useRef(null)
  const face = botFace('', avatar)
  const app = appId ?? defaultAppId
  const appName = harnessLabel(app, apps) || app
  const called = name.trim() || face.name

  const openModels = (opener) => {
    setPicker({ kind: 'model', opener })
    if (models?.app === app) return
    setModels({ app, rows: null })
    Promise.resolve(modelsFor?.(app, machine))
      .then((rows) => setModels({ app, rows: Array.isArray(rows) ? rows : rows?.models ?? [] }))
      .catch(() => setModels({ app, rows: [] }))
  }

  const create = async (event) => {
    event.preventDefault()
    if (saving || !app) return
    setSaving(true)
    setError(null)
    const bot = createBotFromTemplate(null, { id: uniqueBotId(called, existingIds), name: called, harnessId: app })
    Object.assign(bot.config, { avatar, model, permission_mode: permission })
    bot.soul_md = ''
    try {
      await onCreate(bot)
    } catch (err) {
      setError(errorCopy(err))
      setSaving(false)
    }
  }

  const toggle = (kind) => (event) => setPicker(picker?.kind === kind ? null : { kind, opener: event.currentTarget })
  const rows = models?.app === app ? models.rows : null

  return (
    <div className="bp-screen bp-create">
      <form className="bp-create-form" onSubmit={create}>
        <BotFace avatar={avatar} className="bp-create-face" />
        <h2>New bot</h2>
        <label className="bp-create-name">
          <span className="bp-sr">Name</span>
          <input ref={nameRef} type="text" value={name} maxLength={60} autoFocus={!phone} autoComplete="off" spellCheck={false}
            placeholder={face.name} aria-label="Name" onChange={(event) => setName(event.target.value)} />
        </label>
        <BotFacePicker face={face} onPick={setAvatar} />
        <button type="submit" className="bp-primary" disabled={saving || !app}>{saving ? 'Creating…' : `Create ${called}`}</button>
        <p className="bp-form-note" role={error || !app ? 'alert' : undefined}>
          {error ?? (app ? '' : 'Install an App first. A bot runs on one of your Apps.')}
        </p>
        <button type="button" className="bp-disclosure" aria-expanded={more} onClick={() => setMore(!more)}>
          More options <CaretDown size={12} aria-hidden="true" />
        </button>
        <div className={`bp-more${more ? ' is-open' : ''}`} inert={!more}>
          <div>
            <div className="bp-option">
              <span>App</span>
              <button type="button" data-picker="bot-app" aria-haspopup="listbox" aria-expanded={picker?.kind === 'app'} onClick={toggle('app')}>
                {app && <HarnessMark harness={app} size={14} />}<span>{appName}</span><CaretDown size={11} aria-hidden="true" />
              </button>
            </div>
            <div className="bp-option">
              <span>Model</span>
              <button type="button" data-picker="bot-model" aria-haspopup="listbox" aria-expanded={picker?.kind === 'model'}
                onClick={(event) => (picker?.kind === 'model' ? setPicker(null) : openModels(event.currentTarget))}>
                <span>{rows?.find((row) => row.model === model)?.name ?? model ?? 'App default'}</span><CaretDown size={11} aria-hidden="true" />
              </button>
            </div>
            <div className="bp-option">
              <span>Permissions</span>
              <button type="button" data-picker="bot-permission" aria-haspopup="listbox" aria-expanded={picker?.kind === 'permission'} onClick={toggle('permission')}>
                <span>{permissionModeLabel(permission)}</span><CaretDown size={11} aria-hidden="true" />
              </button>
            </div>
          </div>
        </div>
      </form>
      <div className="bp-create-other">
        <button type="button" onClick={onTemplates}><SquaresFour size={14} aria-hidden="true" />Start from a template</button>
        <button type="button" onClick={onImport}><UploadSimple size={14} aria-hidden="true" />Import a bot</button>
      </div>
      {picker?.kind === 'app' && (
        <PickerMenu label="App" portal hideSearch={apps.length < 8} opener={picker.opener} selectedId={app}
          items={apps.map((each) => ({ id: each.id, name: harnessLabel(each) }))} renderIcon={(each) => <HarnessMark harness={each.id} size={16} />}
          onChoose={(id) => { setAppId(id); setModel(null); setPicker(null) }} onClose={() => setPicker(null)} />
      )}
      {picker?.kind === 'model' && (
        <PickerMenu label="Model" portal opener={picker.opener} selectedId={model ?? ''}
          items={[{ id: '', name: 'App default' }, ...(rows ?? []).map((row) => ({ id: row.model, name: row.name ?? row.model })),
            ...(rows ? [] : [{ id: '__loading__', name: 'Loading models…', disabled: true }])]}
          onChoose={(id) => { setModel(id || null); setPicker(null) }} onClose={() => setPicker(null)} />
      )}
      {picker?.kind === 'permission' && (
        <PickerMenu label="Permissions" portal wide hideSearch opener={picker.opener} selectedId={permission}
          items={PERMISSION_MODES.map((mode) => ({ id: mode.id, name: mode.label }))}
          renderSubline={(item) => <span className="nc-item-sub">{PERMISSION_MODES.find((mode) => mode.id === item.id)?.note}</span>}
          onChoose={(id) => { setPermission(id); setPicker(null) }} onClose={() => setPicker(null)} />
      )}
    </div>
  )
}

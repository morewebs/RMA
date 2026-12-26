// A new bot in one step: a name, a face, and what it runs on. The App, the
// model and the permission are already what the person uses, so a name is
// enough, and nothing is kept behind another control.

import { useState } from 'react'
import { SquaresFour, UploadSimple } from '@phosphor-icons/react'
import BotFace from './BotFace.jsx'
import BotFacePicker from './BotFacePicker.jsx'
import { BotRunNotice, BotRunPickers, useBotRun } from './BotRun.jsx'
import { BOT_FACES, botFace, faceAvatar } from './bot-faces.js'
import { openingRun } from './bot-run.js'
import { createBotFromTemplate, slugifyBotId, uniqueBotId } from './bots.js'
import { loadDefaults } from './defaults.js'
import { errorCopy } from './error-copy.js'

/// A face whose name no bot has yet, so the name it suggests is free as well.
const freeFace = (ids) => BOT_FACES.find((face) => !ids.includes(slugifyBotId(face.name))) ?? BOT_FACES[ids.length % BOT_FACES.length]

export default function BotCreate({ existingIds, apps, machine = null, template = null, phone = false, onCreate, onTemplates, onImport }) {
  const [chosenFace, setAvatar] = useState(null)
  const avatar = chosenFace ?? faceAvatar(template ? botFace(template.id).id : freeFace(existingIds).id)
  const [name, setName] = useState(template?.name ?? '')
  // Until something is chosen the defaults follow the Apps as they are read.
  const [picked, setPicked] = useState(null)
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState(null)
  const face = botFace('', avatar)
  const value = picked ?? openingRun(apps, loadDefaults())
  const run = useBotRun(value, machine)
  const called = name.trim() || face.name
  const blocked = saving || !value.harness_id || run.trouble?.blocks === true

  const create = async (event) => {
    event.preventDefault()
    if (blocked) return
    setSaving(true)
    setError(null)
    const bot = createBotFromTemplate(template, { id: uniqueBotId(called, existingIds), name: called, harnessId: value.harness_id })
    Object.assign(bot.config, value, { avatar, effort: run.effort })
    if (!template) bot.soul_md = ''
    try {
      await onCreate(bot)
    } catch (err) {
      setError(errorCopy(err))
      setSaving(false)
    }
  }

  return (
    <div className="bp-screen bp-create">
      <form className="bp-create-form" onSubmit={create}>
        <BotFace avatar={avatar} className="bp-create-face" />
        <h2>{template ? `New bot from ${template.name}` : 'New bot'}</h2>
        <label className="bp-create-name">
          <span className="bp-sr">Name</span>
          <input type="text" value={name} maxLength={60} autoFocus={!phone} autoComplete="off" spellCheck={false}
            placeholder={face.name} aria-label="Name" onChange={(event) => setName(event.target.value)} />
        </label>
        <BotFacePicker face={face} onPick={setAvatar} />
        <BotRunPickers run={run} value={value} disabled={saving} onChange={(patch) => setPicked({ ...value, ...patch })} />
        <BotRunNotice run={run} />
        <button type="submit" className="bp-primary" disabled={blocked}>{saving ? 'Creating…' : `Create ${called}`}</button>
        <p className="bp-form-note" role={error ? 'alert' : undefined}>{error}</p>
      </form>
      <div className="bp-create-other">
        <button type="button" onClick={onTemplates}><SquaresFour size={14} aria-hidden="true" />{template ? 'Other templates' : 'Start from a template'}</button>
        <button type="button" onClick={onImport}><UploadSimple size={14} aria-hidden="true" />Import a bot</button>
      </div>
    </div>
  )
}

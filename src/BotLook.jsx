// A bot's name and face, and the word that calls it.

import { useState } from 'react'
import BotFace from './BotFace.jsx'
import BotFacePicker from './BotFacePicker.jsx'
import { PanelField, PanelFoot, submitted, useSaving } from './bot-panel-parts.jsx'
import { botFace } from './bot-faces.js'
import { normalizeHandle } from './bots.js'

export default function BotLook({ bot, onSave, onDone }) {
  const { config } = bot
  const [draft, setDraft] = useState({ name: config.name, avatar: config.avatar, handle: config.handle })
  const saving = useSaving()
  const change = (patch) => {
    saving.setError(null)
    setDraft({ ...draft, ...patch })
  }
  const changed = ['name', 'avatar', 'handle'].some((key) => (draft[key] ?? '') !== (config[key] ?? ''))
  const save = async () => {
    const name = draft.name.trim()
    if (!name) return saving.setError('Give this bot a name.')
    const handle = normalizeHandle(draft.handle)
    if (!handle.ok) return saving.setError(handle.error)
    if (!changed) return onDone()
    return await saving.run(() => onSave({ config: { name, avatar: draft.avatar, handle: handle.value } })) && onDone()
  }
  return (
    <form className="bp-section bp-form bp-look" onSubmit={submitted(save)}>
      <BotFace botId={config.id} avatar={draft.avatar} />
      <PanelField label="Name">
        <input type="text" className="pv" value={draft.name} maxLength={60} autoComplete="off" spellCheck={false} data-panel-first
          onChange={(event) => change({ name: event.target.value })} />
      </PanelField>
      <BotFacePicker face={botFace(config.id, draft.avatar)} onPick={(avatar) => change({ avatar })} />
      <PanelField label="Called with" note={`Write @${draft.handle.replace(/^@+/, '') || config.handle} in any message to bring it in.`}>
        <input type="text" value={`@${draft.handle.replace(/^@+/, '')}`} maxLength={49} autoComplete="off" spellCheck={false} autoCapitalize="none"
          onChange={(event) => change({ handle: event.target.value.replace(/^@+/, '').toLowerCase() })} />
      </PanelField>
      <PanelFoot saving={saving} changed={changed} onCancel={onDone} />
    </form>
  )
}

// Groups: two or more bots in one conversation, passing work between them.

import { useState } from 'react'
import { ChatCircleDots, X } from '@phosphor-icons/react'
import BotFace from './BotFace.jsx'
import { GroupFace } from './BotList.jsx'
import { MAX_HANDOFF_HOPS } from './bots.js'

export default function BotGroups({ bots, groups, onSaveGroup, onDeleteGroup, onOpen, onNewBot }) {
  const [draft, setDraft] = useState(null)
  const [saving, setSaving] = useState(false)
  const byId = new Map(bots.map((bot) => [bot.config.id, bot]))
  const begin = () => setDraft({ name: '', bot_ids: bots.slice(0, 2).map((bot) => bot.config.id) })
  const save = async (event) => {
    event.preventDefault()
    if (!draft?.name.trim() || draft.bot_ids.length < 2 || saving) return
    setSaving(true)
    if (await onSaveGroup({ name: draft.name.trim(), bot_ids: draft.bot_ids })) setDraft(null)
    setSaving(false)
  }
  const flip = (id) => setDraft({
    ...draft, bot_ids: draft.bot_ids.includes(id) ? draft.bot_ids.filter((each) => each !== id) : [...draft.bot_ids, id],
  })

  return (
    <div className="bp-screen bp-groups" role="region" aria-label="Bot Groups">
      <header>
        <h2>Groups</h2>
        <p>One conversation with several bots. They pass work on with @mentions, up to {MAX_HANDOFF_HOPS} times per message.</p>
      </header>
      {bots.length < 2 ? (
        <div className="bp-empty">
          <p>A group needs at least two bots.</p>
          <button type="button" className="bt-btn bt-btn--sm" onClick={onNewBot}>Create a bot</button>
        </div>
      ) : draft ? (
        <form className="bp-group-form" onSubmit={save}>
          <input type="text" value={draft.name} placeholder="Release crew" aria-label="Group name" autoFocus
            onChange={(event) => setDraft({ ...draft, name: event.target.value })} />
          <div className="bp-group-picks" role="group" aria-label="Bots in this group">
            {bots.map(({ config }) => (
              <button key={config.id} type="button" aria-pressed={draft.bot_ids.includes(config.id)} onClick={() => flip(config.id)}>
                <BotFace botId={config.id} avatar={config.avatar} /><span className="pv">{config.name}</span>
              </button>
            ))}
          </div>
          <div className="bp-actions">
            <button type="button" className="bt-btn bt-btn--sm" onClick={() => setDraft(null)}>Cancel</button>
            <button type="submit" className="bt-btn bt-btn--sm bt-btn--primary" disabled={!draft.name.trim() || draft.bot_ids.length < 2 || saving}>Create group</button>
          </div>
        </form>
      ) : (
        <>
          <ul className="bp-group-list">
            {groups.map((group) => {
              const members = group.bot_ids.map((id) => byId.get(id)).filter(Boolean)
              return (
                <li key={group.id}>
                  <GroupFace bots={members} />
                  <span className="bp-row-text"><b className="pv">{group.name}</b><small className="pv">{members.map((bot) => bot.config.name).join(', ')}</small></span>
                  {members.length > 0 && (
                    <button type="button" className="bt-btn bt-btn--sm" onClick={() => onOpen(group.id)}><ChatCircleDots size={13} aria-hidden="true" />Open group chat</button>
                  )}
                  <button type="button" className="bp-icon" aria-label={`Remove group ${group.name}`} title="Remove group" onClick={() => onDeleteGroup(group.id)}>
                    <X size={14} aria-hidden="true" />
                  </button>
                </li>
              )
            })}
          </ul>
          {groups.length === 0 && <p className="bp-none">No bot groups yet.</p>}
          <button type="button" className="bt-btn bt-btn--sm" onClick={begin}>New group</button>
        </>
      )}
    </div>
  )
}

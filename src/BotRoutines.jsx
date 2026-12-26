// Every bot's routines in one list, for the Automations page. A bot's name
// opens the same routines in its own panel, beside the conversation.

import { useCallback, useEffect, useMemo, useState } from 'react'
import { CaretRight } from '@phosphor-icons/react'
import BotFace from './BotFace.jsx'
import RoundUp from './RoundUp.jsx'
import RoutineEditor from './RoutineEditor.jsx'
import RoutineList, { RoutineFindings, useRoutines } from './RoutineList.jsx'
import Toggle from './Toggle.jsx'
import { botsView } from './bot-chats.js'
import { createBotsClient, toggleBotAutomation } from './bots.js'
import { errorCopy } from './error-copy.js'
import { botPanelRequest, routinesByBot } from './routines.js'
import { useConsole } from './state/console.jsx'

/// `adding` is held by the page: its own button starts a new routine.
export default function BotRoutines({ onOpenChat, adding = false, onAdding }) {
  const api = useConsole()?.api ?? null
  const client = useMemo(() => createBotsClient({ api }), [api])
  const list = useRoutines(api)
  const [workspace, setWorkspace] = useState(null)
  const [error, setError] = useState(null)
  const [editing, setEditing] = useState(null)

  const readBots = useCallback(async () => {
    try {
      setWorkspace((await client.list()).workspace)
    } catch (err) {
      setError(errorCopy(err))
    }
  }, [client])
  useEffect(() => { void readBots() }, [readBots])

  const bots = useMemo(() => (workspace?.bots ?? []).filter((bot) => bot.config.deleted_at == null), [workspace])
  const groups = useMemo(() => routinesByBot(list.rows, bots), [list.rows, bots])
  const nameOf = (id) => bots.find((bot) => bot.config.id === id)?.config.name ?? id
  const openBot = (id, section = 'routines') => {
    botPanelRequest.send({ bot: id, section })
    onOpenChat?.(botsView(id))
  }
  const switchImported = async (bot, id) => {
    setError(null)
    try {
      setWorkspace((await client.saveBot(toggleBotAutomation(bot, id), workspace)).workspace)
    } catch (err) {
      setError(errorCopy(err))
    }
  }
  const close = () => { setEditing(null); onAdding(false) }
  const known = list.known && workspace
  const wrong = error ?? list.error

  return (
    <div className="rt-all">
      {wrong && <p className="bp-error" role="alert">{wrong}</p>}
      {list.findings.length > 0 && (
        <section className="rt-bot" aria-label="What your bots noticed">
          <h2>What your bots noticed</h2>
          <RoutineFindings api={api} list={list} findings={list.findings} nameOf={nameOf} />
        </section>
      )}
      {!known ? <p className="bp-hint" role="status">Loading routines…</p> : groups.length === 0 ? (
        <div className="rt-none">
          <p>{bots.length ? 'A routine is something a bot does without being asked, like a report every morning.' : 'Routines belong to bots, and you have no bot yet.'}</p>
          {bots.length
            ? <button type="button" className="bt-btn" onClick={() => onAdding(true)}>New routine</button>
            : <button type="button" className="bt-btn" onClick={() => onOpenChat?.(botsView())}>Make a bot</button>}
        </div>
      ) : groups.map(({ id, bot, rows }) => (
        <section key={id} className="rt-bot" aria-label={`Routines of ${nameOf(id)}`}>
          <h2>
            <button type="button" title="Open this bot's routines" disabled={!bot} onClick={() => openBot(id)}>
              <BotFace botId={id} avatar={bot?.config.avatar} dim={bot?.config.paused} /><span className="pv">{nameOf(id)}</span>
              {bot?.config.paused && <small>Paused, so nothing below runs</small>}
              <CaretRight size={12} aria-hidden="true" />
            </button>
          </h2>
          <RoutineList api={api} list={list} rows={rows} onEdit={setEditing} onRan={(row, chat) => onOpenChat?.(botsView(row.bot_id, chat))}>
            {(bot?.automations ?? []).map((each) => (
              <li key={each.id}>
                <span><b className="pv">{each.name}</b><small className="pv">{each.schedule_or_event || each.trigger_type} · came with the bot</small></span>
                <Toggle checked={!each.paused} label={`${each.paused ? 'Resume' : 'Pause'} ${each.name}`} onChange={() => void switchImported(bot, each.id)} />
              </li>
            ))}
          </RoutineList>
        </section>
      ))}
      {bots.length > 0 && <RoundUp api={api} bots={bots} onSwept={list.reload} />}
      {(adding || editing) && workspace && (
        <RoutineEditor api={api} bot={editing ? bots.find((bot) => bot.config.id === editing.bot_id) ?? null : null} bots={bots} row={editing} onSaved={list.reload}
          onConnect={(id) => { close(); openBot(id, 'connections') }} onClose={close} />
      )}
    </div>
  )
}

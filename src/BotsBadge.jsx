// How many bots wait for an answer, on the way into Bots. Amber, like every
// other place that needs you, and it takes no room from the label beside it.

import { useContext, useMemo, useSyncExternalStore } from 'react'
import { sessionsById } from './bot-chats.js'
import { botNames, subscribeBotNames } from './bot-names.js'
import { ConsoleContext } from './state/console.jsx'
import { botsWaiting } from './use-bot-desk.js'
import './update-badge.css'

export default function BotsBadge() {
  // The sidebar's tiles are also drawn on their own, with no console around.
  const { sessions, chats, archived } = useContext(ConsoleContext) ?? {}
  const names = useSyncExternalStore(subscribeBotNames, botNames, botNames)
  const count = useMemo(
    () => botsWaiting({ sessions, chats, byId: sessionsById(sessions ?? []), archived, names }).size,
    [sessions, chats, archived, names],
  )
  if (!count) return null
  const label = `${count} ${count === 1 ? 'bot needs' : 'bots need'} you`
  return (
    <span className="pg-update-badge pg-update-badge--needs" title={label}>
      <span aria-hidden="true">{count > 9 ? '9+' : count}</span>
      <span className="pg-update-badge-label">, {label}</span>
    </span>
  )
}

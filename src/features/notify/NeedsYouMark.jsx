// The title bar's count of chats that wait for an answer where the person
// cannot see them. It opens the one that has waited longest.

import { useMemo, useSyncExternalStore } from 'react'
import { useConsole } from '../../state/console.jsx'
import { openChat } from './notify.js'
import { visibleRequests, waitingElsewhere } from './waiting.js'
import './needs-you-mark.css'

/** `visible` is the ids of the chats on screen, joined by commas. */
export default function NeedsYouMark({ visible = '' }) {
  const { sessions, sessionsAnswered, chats, archived, devices, thisDevice } = useConsole()
  const inSidebar = useSyncExternalStore(visibleRequests.subscribe, visibleRequests.read, visibleRequests.read)
  const rows = useMemo(
    () => (sessionsAnswered
      ? waitingElsewhere({ sessions, chats, archived, devices, thisDevice }, { visible: visible.split(','), inSidebar })
      : []),
    [sessions, sessionsAnswered, chats, archived, devices, thisDevice, visible, inSidebar],
  )
  if (!rows.length) return null
  const label = `${rows.length} ${rows.length === 1 ? 'chat needs' : 'chats need'} you. Open ${rows.length === 1 ? 'it' : 'the one waiting longest'}`
  return (
    <button type="button" className="ny-mark" title={label} aria-label={label} onClick={() => openChat(rows[0].id)}>
      <i aria-hidden="true" />
      <span className="ny-mark-words">Needs you</span>
      <span className="ny-mark-count">{rows.length > 9 ? '9+' : rows.length}</span>
    </button>
  )
}

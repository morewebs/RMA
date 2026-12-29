import { useRef, useState } from 'react'
import { DotsThree } from '@phosphor-icons/react'
import ContextMenu from './ContextMenu.jsx'
import PickerMenu from './PickerMenu.jsx'
import { botOf } from './bot-chats.js'
import { HarnessMark } from './brand-marks.jsx'
import { changeProblem } from './cloud-teams.js'
import { chatTitle } from './shape.js'
import { sharedChatsChanged } from './share-chat.js'
import { useConsole } from './state/console.jsx'
import { isNativeChatId } from './state/native-chats.js'
import { handedTo, needsAnswer, shareOwner, shareState } from './state/shared-chat.js'
import { useShareChat } from './useShareChat.jsx'

/** The chats a team shares: one line each, and the whole line opens it. */
export default function TeamChats({ team, shares, onOpen, onStop }) {
  const { rows, problem, refresh } = shares
  const { sessions, archived } = useConsole()
  const sharing = useShareChat()
  const [choosing, setChoosing] = useState(false)
  const [menu, setMenu] = useState(null)
  const [note, setNote] = useState(null)
  const opener = useRef(null)
  const viewer = team.role === 'viewer'
  // Your own chats that can be shared from here, the latest first.
  const mine = viewer ? [] : (sessions ?? [])
    .filter((row) => !isNativeChatId(row.id) && !botOf(row) && !row.parent?.chat && !archived?.has(row.id) && sharing.allowed(row))
    .sort((a, b) => (b.updated_at ?? 0) - (a.updated_at ?? 0))

  const stop = async (row) => {
    setNote(null)
    try {
      await onStop(row)
      setNote({ text: `Not shared any more: ${row.title}.` })
    } catch (error) {
      setNote({ text: changeProblem(error), problem: true })
    }
  }
  const share = (id) => {
    setChoosing(false)
    const row = mine.find((chat) => chat.id === id)
    if (row) {
      sharing.ask({ id: row.id, title: chatTitle(row), executor: row.executor, harness: row.harness }, {
        team: team.id,
        onDone: () => {
          refresh()
          sharedChatsChanged()
        },
      })
    }
  }

  return (
    <div className="teams-chats-tab">
      {mine.length > 0 && (
        <button ref={opener} type="button" className="teams-btn" aria-haspopup="listbox" aria-expanded={choosing} data-picker="share-a-chat"
          onClick={() => setChoosing((open) => !open)}>Share a chat</button>
      )}
      {choosing && (
        <PickerMenu label="Chats" searchPlaceholder="Search your chats" portal opener={opener.current}
          items={mine.map((row) => ({ id: row.id, name: chatTitle(row), veiled: true, harness: row.harness }))}
          renderIcon={(item) => <HarnessMark harness={item.harness} size={14} />}
          onClose={() => setChoosing(false)} onChoose={share} />
      )}
      {note && <p className={note.problem ? 'teams-notice is-problem' : 'teams-notice'} role="status"><span className="pv">{note.text}</span></p>}
      {problem ? (
        <div className="teams-problem" role="alert">
          <p>{problem}</p>
          <button type="button" className="teams-btn" onClick={refresh}>Retry</button>
        </div>
      ) : !rows ? (
        <div className="teams-skeleton" role="status" aria-label="Loading shared chats">
          {Array.from({ length: 3 }, (_, at) => <span key={at} className="teams-skeleton-row"><i className="skeleton-shape" /><i className="skeleton-shape" /></span>)}
        </div>
      ) : !rows.length ? (
        <p className="teams-empty">
          {viewer ? 'No shared chats yet.' : 'No shared chats yet. Share one here, or from any chat’s menu. Your team reads it live and can continue it in a copy.'}
        </p>
      ) : (
        <ul className="teams-roster">
          {rows.map((row) => (
            <li key={row.id} className="teams-row teams-chat" data-off={row.online ? undefined : ''}>
              <button type="button" className="teams-chat-open" onClick={() => onOpen(row)}>
                <HarnessMark harness={row.app} size={16} />
                <span className="teams-chat-name pv" dir="auto">{row.title}</span>
                <span className={row.mine ? 'teams-chat-who' : 'teams-chat-who pv'}>{shareOwner(row)}{row.mine && handedTo(row) && <>, <span className="pv">{handedTo(row)}</span> can reply</>}</span>
                <span className="teams-chat-state" data-asks={needsAnswer(row) ? '' : undefined}>{shareState(row)}</span>
              </button>
              {row.can_stop && (
                <button type="button" className="teams-icon-btn" aria-label={`Actions for ${row.title}`} title="Actions" aria-haspopup="menu"
                  aria-expanded={menu?.row.id === row.id} onClick={(event) => setMenu(menu ? null : { row, anchor: event.currentTarget })}>
                  <DotsThree size={18} weight="bold" aria-hidden="true" />
                </button>
              )}
            </li>
          ))}
        </ul>
      )}
      {menu && (
        <ContextMenu anchor={menu.anchor} label="Shared chat" onClose={() => setMenu(null)}
          items={[{ label: 'Stop sharing', onSelect: () => stop(menu.row) }]} />
      )}
      {sharing.modal}
    </div>
  )
}

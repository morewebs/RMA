// A bot's conversation, the way a messenger shows one: who it is on top, the
// chat, and everything else about the bot in a panel beside it. The chat is
// the ordinary chat view; this only puts the bot around it.

import { useEffect, useRef, useState } from 'react'
import {
  ArrowCounterClockwise, CaretLeft, DotsThree, FileText, Pause, Play, PushPin, PushPinSlash,
} from '@phosphor-icons/react'
import ChatView from './ChatView.jsx'
import BotStart from './BotStart.jsx'
import ContextMenu from './ContextMenu.jsx'
import { hostChatMenu, openChatMenu } from './chat-menu-host.js'
import { aroundMenu } from './chat-menu.js'
import { ChatSkeleton } from './web/ConsoleSkeleton.jsx'
import { STATUS_WORDS } from './bot-chats.js'
import { ConsoleContext } from './state/console.jsx'

/// The app's own console around the chat: inside Bots the console can be the
/// one of another machine, and a chat already knows which machine it is on.
function InShell({ shell, children }) {
  return shell ? <ConsoleContext.Provider value={shell}>{children}</ConsoleContext.Provider> : children
}

export default function BotConversation({
  name, face, status = null, chat = null, loading = false, aside = null, deleted = false, waiting = null, cards = null,
  start = null, onRun = null, shell = null, chatProps = null, phone = false, onBack, onReturn,
  canStartFresh = false, onStartFresh, pinned, paused, onPin = null, onPause = null,
  panel, panelOpen, onPanel, banner = null, onDismissBanner,
}) {
  const [menu, setMenu] = useState(null)
  const [asking, setAsking] = useState(false)
  const [toolsSlot, setToolsSlot] = useState(null)
  const bridge = useRef(null)
  const root = useRef(null)
  const nameButton = useRef(null)
  const yes = useRef(null)
  const chatId = chat?.id ?? null

  useEffect(() => setAsking(false), [chatId])
  useEffect(() => {
    if (asking) yes.current?.focus()
  }, [asking])
  // A conversation opens ready to type in. Not on a phone, where the keyboard
  // would cover what was just opened.
  useEffect(() => {
    if (!chatId || phone || deleted) return undefined
    const frame = requestAnimationFrame(() => {
      // Search opened it at a message, which has the focus and its ring.
      if (document.activeElement?.matches?.('[data-search-reveal]')) return
      const typing = document.activeElement?.closest?.('input, textarea, [role="dialog"]')
      if (!typing || root.current?.contains(typing)) root.current?.querySelector('.cv-foot textarea')?.focus({ preventScroll: true })
    })
    return () => cancelAnimationFrame(frame)
  }, [chatId, phone, deleted])

  const closePanel = () => {
    onPanel(false)
    nameButton.current?.focus({ preventScroll: true })
  }
  const startFresh = () => {
    setAsking(false)
    onStartFresh()
  }

  // The bot's own rows, around the menu of the chat it is in.
  const botRows = () => ({
    before: [
      ...(canStartFresh ? [{ label: 'Start fresh', icon: <ArrowCounterClockwise size={14} />, onSelect: () => setAsking(true) }] : []),
      ...(onPin ? [{ label: pinned ? 'Unpin' : 'Pin', icon: pinned ? <PushPinSlash size={14} /> : <PushPin size={14} />, onSelect: onPin }] : []),
      ...(onPause ? [{ label: paused ? 'Resume' : 'Pause', icon: paused ? <Play size={14} /> : <Pause size={14} />, onSelect: onPause }] : []),
      ...(chat && bridge.current?.toggleCanvas ? [{ label: 'Canvas', icon: <FileText size={14} />, onSelect: () => bridge.current.toggleCanvas() }] : []),
    ],
    after: deleted ? [] : [{ label: `About ${name}`, icon: <span className="bp-menu-face">{face}</span>, onSelect: () => onPanel(true) }],
  })
  // From the "..." button (`anchor`) or a right-click (`x`, `y`), which brings
  // the pane's own rows.
  const openMenu = ({ before = [], after = [], ...at }) => {
    const own = botRows()
    const rows = { before: aroundMenu(before, own.before), after: aroundMenu(own.after, after) }
    const opening = !at.anchor || menu?.anchor !== at.anchor
    if (chat && openChatMenu(chat.id, { ...at, label: name, ...rows, onClose: () => setMenu(null) })) setMenu(opening ? { ...at, chat: true } : null)
    else setMenu(opening ? { ...at, ...rows } : null)
  }
  const menuId = `bot:${chat?.id ?? name}`
  const latestMenu = useRef(openMenu)
  latestMenu.current = openMenu
  useEffect(() => hostChatMenu(menuId, { open: (at) => latestMenu.current(at) }), [menuId])

  return (
    <section ref={root} className={`bp-conv${panelOpen ? ' has-panel' : ''}`} aria-label={name} data-chat-menu={menuId}
      onKeyDown={(event) => {
        if (event.key !== 'Escape' || event.defaultPrevented) return
        if (asking) { event.preventDefault(); event.stopPropagation(); setAsking(false) }
        else if (panelOpen && event.target.closest?.('.bp-panel')) { event.preventDefault(); event.stopPropagation(); closePanel() }
      }}>
      <div className="bp-talk" inert={phone && panelOpen}>
        <header className="bp-head">
          {phone && (
            <button type="button" className="bp-icon" aria-label="Back to bots" title="Back" onClick={onBack}><CaretLeft size={18} aria-hidden="true" /></button>
          )}
          <button ref={nameButton} type="button" className="bp-who" aria-expanded={panelOpen} disabled={deleted}
            title={deleted ? undefined : `About ${name}`} onClick={() => onPanel(!panelOpen)}>
            {face}<strong className="pv">{name}</strong>
          </button>
          {aside
            ? <span className="bp-head-aside pv">{aside}</span>
            : <span className={`bp-head-status${status ? ` is-${status}` : ''}`} role="status">{status && status !== 'unread' ? STATUS_WORDS[status] : ''}</span>}
          <span className="bp-head-team" ref={setToolsSlot} />
          {aside && !deleted && <button type="button" className="bp-link" onClick={onReturn}>Back to the conversation</button>}
          <button type="button" className="bp-icon" aria-label="More" title="More" aria-haspopup="menu" aria-expanded={Boolean(menu?.anchor)}
            onClick={(event) => openMenu({ anchor: event.currentTarget })}><DotsThree size={20} weight="bold" aria-hidden="true" /></button>
          <div className={`bp-fresh${asking ? ' is-open' : ''}`} inert={!asking} role="group" aria-label="Start fresh">
            <p>Start a new conversation? {name} keeps its memory.</p>
            <button type="button" className="bt-btn bt-btn--sm" onClick={() => setAsking(false)}>Cancel</button>
            <button ref={yes} type="button" className="bt-btn bt-btn--sm bt-btn--primary" onClick={startFresh}>Start fresh</button>
          </div>
        </header>
        {banner && (
          <p className="bp-banner" role="alert"><span>{banner}</span><button type="button" onClick={onDismissBanner}>Dismiss</button></p>
        )}
        <div className="bp-stage">
          {chat ? (
            <InShell shell={shell}>
              <ChatView key={chat.id} chat={chat} {...chatProps} toolsSlot={toolsSlot} popoutActionsRef={bridge}
                bot={{ name, deleted, waiting, cards, onRun, onStartFresh: () => setAsking(true) }} />
            </InShell>
          ) : loading ? <ChatSkeleton /> : start && <BotStart {...start} cards={cards} />}
        </div>
      </div>
      <button type="button" className="bp-scrim" tabIndex={-1} aria-hidden="true" onClick={closePanel} />
      <aside className="bp-panel" inert={!panelOpen} aria-label={`About ${name}`}>
        <div>{panel(closePanel, { onCanvas: chat && !phone ? () => bridge.current?.toggleCanvas?.() : null })}</div>
      </aside>
      {menu && !menu.chat && <ContextMenu x={menu.x} y={menu.y} anchor={menu.anchor} label={name} onClose={() => setMenu(null)} items={aroundMenu(menu.before, menu.after)} />}
    </section>
  )
}

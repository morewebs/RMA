// A bot's conversation, the way a messenger shows one: who it is on top, the
// chat, and everything else about the bot in a panel beside it. The chat is
// the ordinary chat view; this only puts the bot around it.

import { useEffect, useRef, useState } from 'react'
import {
  ArrowClockwise, ArrowCounterClockwise, CaretLeft, ChatCircleText, Copy, DotsThree, FileText, Info, ListDashes, Pause, Play, PushPin, PushPinSlash,
} from '@phosphor-icons/react'
import ChatView from './ChatView.jsx'
import BotStart from './BotStart.jsx'
import ContextMenu from './ContextMenu.jsx'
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
  canStartFresh = false, onStartFresh, pinned, paused, onPin = null, onPause = null, onChanges,
  panel, panelOpen, onPanel, banner = null, onDismissBanner,
}) {
  const [menu, setMenu] = useState(null)
  const [asking, setAsking] = useState(false)
  const [teamSlot, setTeamSlot] = useState(null)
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

  const items = () => {
    const view = chat ? bridge.current : null
    return [
      ...(canStartFresh ? [{ label: 'Start fresh', icon: <ArrowCounterClockwise size={14} />, onSelect: () => setAsking(true) }, { divider: true }] : []),
      ...(onPin ? [{ label: pinned ? 'Unpin' : 'Pin', icon: pinned ? <PushPinSlash size={14} /> : <PushPin size={14} />, onSelect: onPin }] : []),
      ...(onPause ? [{ label: paused ? 'Resume' : 'Pause', icon: paused ? <Play size={14} /> : <Pause size={14} />, onSelect: onPause }] : []),
      ...(view ? [
        ...(onPin || onPause ? [{ divider: true }] : []),
        ...(view.toggleSideChat && !deleted ? [{ label: 'Side chat', icon: <ChatCircleText size={14} />, onSelect: view.toggleSideChat }] : []),
        ...(view.toggleCanvas ? [{ label: 'Canvas', icon: <FileText size={14} />, onSelect: view.toggleCanvas }] : []),
        ...(onChanges ? [{ label: 'Changes', icon: <ListDashes size={14} />, onSelect: onChanges }] : []),
        { label: 'Copy conversation', icon: <Copy size={14} />, disabled: !view.cleanCopyable, onSelect: () => view.copyClean() },
        { label: 'Refresh', icon: <ArrowClockwise size={14} />, disabled: !view.refresh, onSelect: () => view.refresh?.() },
        { label: 'Details', icon: <Info size={14} />, onSelect: () => view.openDetails() },
      ] : []),
      ...(!deleted ? [{ divider: true }, { label: `About ${name}`, icon: <span className="bp-menu-face">{face}</span>, onSelect: () => onPanel(true) }] : []),
    ]
  }

  return (
    <section ref={root} className={`bp-conv${panelOpen ? ' has-panel' : ''}`} aria-label={name}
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
          <span className="bp-head-team" ref={setTeamSlot} />
          {aside && !deleted && <button type="button" className="bp-link" onClick={onReturn}>Back to the conversation</button>}
          <button type="button" className="bp-icon" aria-label="More" title="More" aria-haspopup="menu" aria-expanded={Boolean(menu)}
            onClick={(event) => setMenu(menu ? null : event.currentTarget)}><DotsThree size={20} weight="bold" aria-hidden="true" /></button>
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
              <ChatView key={chat.id} chat={chat} {...chatProps} teamSlot={teamSlot} popoutActionsRef={bridge}
                bot={{ name, deleted, waiting, cards, onRun, onStartFresh: () => setAsking(true) }} />
            </InShell>
          ) : loading ? <ChatSkeleton /> : start && <BotStart {...start} cards={cards} />}
        </div>
      </div>
      <button type="button" className="bp-scrim" tabIndex={-1} aria-hidden="true" onClick={closePanel} />
      <aside className="bp-panel" inert={!panelOpen} aria-label={`About ${name}`}>
        <div>{panel(closePanel, { onCanvas: chat && !phone ? () => bridge.current?.toggleCanvas?.() : null })}</div>
      </aside>
      {menu && <ContextMenu anchor={menu} label={name} onClose={() => setMenu(null)} items={items()} />}
    </section>
  )
}

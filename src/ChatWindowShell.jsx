import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { AppWindow, ArrowSquareIn, DotsThree, PushPin } from '@phosphor-icons/react'
import { getCurrentWindow } from '@tauri-apps/api/window'
import ComponentBoundary from './ComponentBoundary.jsx'
import ChatView from './ChatView.jsx'
import ContextMenu from './ContextMenu.jsx'
import DaemonStatus from './DaemonStatus.jsx'
import LoadingIndicator from './LoadingIndicator.jsx'
import RenameChatModal from './RenameChatModal.jsx'
import ViewBoundary from './ViewBoundary.jsx'
import { onAppRequest } from './app-requests.js'
import { onBrowserRequest } from './browser-placement.js'
import { folderName } from './chat-header.js'
import { openChatMenu } from './chat-menu-host.js'
import {
  dockChatWindow,
  forwardChatWindowAction,
  getChatWindowState,
  openChatWindow,
  popoutWindowTitle,
  setChatWindowPin,
  showMainWindow,
  updateChatWindow,
} from './chat-windows.js'
import { carryAppDraft } from './app-selection.js'
import { composerDrafts } from './composer-drafts.js'
import { addAttachment } from './attachments.js'
import { isMac, useShortcut } from './keyboard.jsx'
import { PhoneLayoutContext } from './phone-layout.js'
import { hasTauri, isMobile } from './platform.js'
import { onPopup } from './popups.js'
import { usePrivacyMode } from './privacy.js'
import { signedIn } from './cloud.js'
import { TeamsContext } from './use-team.js'
import { overlayCarried, overlayStale, shownTitle } from './rename-chat.js'
import { chatTitle } from './shape.js'
import { useConsole } from './state/console.jsx'
import StaleNotice from './StaleNotice.jsx'
import { useLookingPresence } from './features/notify/NotifyWatcher.jsx'
import { displayWord } from './status-words.js'
import { onBesideRequest } from './team-placement.js'
import { textFieldOf, textMenuItems } from './text-menu.js'
import './titlebar.css'
import './chat-window.css'

const MAC = isMac && !isMobile

function CaptionGlyph({ kind }) {
  return (
    <svg className="tb-glyph" width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
      {kind === 'minimize' && <path d="M0 5.5h10" />}
      {kind === 'maximize' && <rect x="0.5" y="0.5" width="9" height="9" />}
      {kind === 'restore' && (
        <>
          <rect x="0.5" y="2.5" width="7" height="7" />
          <path d="M2.5 2.5V0.5h7v7h-2" />
        </>
      )}
      {kind === 'close' && <path d="M0.5 0.5l9 9M9.5 0.5l-9 9" />}
    </svg>
  )
}

export default function ChatWindowShell({ initialChatId }) {
  const {
    sessions,
    sessionsAnswered,
    chats,
    connection,
    ensureChat,
    watchChats,
    renameChat,
    firstNameFor,
    setChatArchived,
    retryDaemon,
    reconnecting,
    refreshChat,
    api,
    cloud,
  } = useConsole()
  const privacy = usePrivacyMode()
  const [activeChatId, setActiveChatId] = useState(initialChatId)
  // The main window stays quiet about a chat this one has in front of the person.
  useLookingPresence(activeChatId ?? '')
  const [pinned, setPinned] = useState(false)
  const [maximized, setMaximized] = useState(false)
  const [menuAnchor, setMenuAnchor] = useState(null)
  const [textMenu, setTextMenu] = useState(null)
  const [renaming, setRenaming] = useState(null)
  const [renamed, setRenamed] = useState({})
  const [everConnected, setEverConnected] = useState(false)
  const popoutActionsRef = useRef(null)
  // Sharing asks for the teams when it is used: this window keeps no list.
  const account = signedIn(cloud) ? cloud.account?.id : null
  const teamsForChats = useMemo(() => (account ? {
    accountId: account, teams: null, openTeams: null,
    request: (method, path, body, signal) => api.call(method, '/cloud/teams' + path, body, { signal }),
  } : null), [account, api])
  const [toolsSlot, setToolsSlot] = useState(null)
  const [accountName, setAccountName] = useState(null)

  useEffect(() => {
    if (connection.state === 'connected') setEverConnected(true)
  }, [connection.state])

  // Sync window maximize state and initial always-on-top pin state from Tauri.
  useEffect(() => {
    if (!hasTauri || isMobile) return
    const win = getCurrentWindow()
    let disposed = false
    const syncMaximized = async () => {
      try {
        const next = await win.isMaximized()
        if (!disposed) setMaximized(next)
      } catch {
        /* window gone */
      }
    }
    syncMaximized()
    getChatWindowState()
      .then((state) => {
        if (!disposed && state) setPinned(Boolean(state.pinned))
      })
      .catch(() => {})
    const unlisten = win.onResized(() => {
      if (!disposed) syncMaximized()
    })
    return () => {
      disposed = true
      unlisten.then((fn) => fn()).catch(() => {})
    }
  }, [])

  const session = useMemo(
    () => (sessions ?? []).find((s) => s.id === activeChatId) ?? null,
    [sessions, activeChatId],
  )
  const chat = chats[activeChatId] ?? null

  // Hydrate and stream only this conversation in this standalone window.
  useEffect(() => {
    if (session && !chat) ensureChat(session)
  }, [session, chat, ensureChat])

  useEffect(() => {
    watchChats(chat ? [chat.id] : [])
  }, [chat?.id, watchChats]) // eslint-disable-line react-hooks/exhaustive-deps

  // Clear optimistic rename overlay once the console's own record catches up.
  useEffect(() => {
    if (!renamed[activeChatId]) return
    const known = chat?.updated_at ?? session?.updated_at
    if (overlayStale(renamed[activeChatId]?.stamp ?? null, known) || overlayCarried(renamed[activeChatId], chat?.title ?? session?.title)) {
      setRenamed((current) => {
        const next = { ...current }
        delete next[activeChatId]
        return next
      })
    }
  }, [activeChatId, chat?.updated_at, session?.updated_at, chat?.title, session?.title, renamed])

  const displayTitle = shownTitle(
    renamed[activeChatId]?.name ?? renamed[activeChatId],
    chatTitle({ title: chat?.title ?? session?.title }),
  )

  // Keep native taskbar / Alt+Tab window title synced with the live chat name.
  useEffect(() => {
    if (!hasTauri || isMobile) return
    const clean = privacy ? 'RMA' : popoutWindowTitle(displayTitle)
    updateChatWindow({ chatId: activeChatId, title: clean }).catch(() => {})
  }, [activeChatId, displayTitle, privacy])

  const liveStatus = displayWord(chat?.status ?? session?.status)
  const showDot = ['starting', 'running', 'waiting', 'failed'].includes(liveStatus)

  const closeWindow = useCallback(() => {
    if (hasTauri) getCurrentWindow().close().catch(() => {})
  }, [])

  const windowAction = (method) => () => {
    if (hasTauri) getCurrentWindow()[method]()
  }

  const togglePin = useCallback(async () => {
    const wanted = !pinned
    setPinned(wanted)
    try {
      const actual = await setChatWindowPin(wanted)
      setPinned(Boolean(actual))
    } catch {
      setPinned(!wanted)
    }
  }, [pinned])

  const dockToMain = useCallback(() => {
    dockChatWindow(activeChatId).catch(() => {})
  }, [activeChatId])

  const revealMain = useCallback(() => {
    showMainWindow().catch(() => {})
  }, [])

  const openRename = useCallback(() => {
    if (!activeChatId) return
    setRenaming({
      id: activeChatId,
      title: displayTitle,
      synced: Boolean(chat?.executor ?? session?.executor),
      original: null,
    })
    firstNameFor?.(activeChatId).then((original) => {
      if (original) {
        setRenaming((current) => (current?.id === activeChatId ? { ...current, original } : current))
      }
    })
  }, [activeChatId, displayTitle, chat?.executor, session?.executor, firstNameFor])

  const renameTo = async (id, next) => {
    setRenamed((map) => ({ ...map, [id]: { name: next, stamp: null } }))
    try {
      const saved = await renameChat(id, next)
      setRenamed((map) => ({ ...map, [id]: { name: next, stamp: saved?.updated_at ?? null } }))
    } catch (err) {
      setRenamed((map) => {
        const left = { ...map }
        delete left[id]
        return left
      })
      throw err
    }
  }

  const archiveThisChat = useCallback(async () => {
    if (!activeChatId) return
    const ok = await setChatArchived(activeChatId, true)
    if (ok !== false) closeWindow()
  }, [activeChatId, setChatArchived, closeWindow])

  // Wire cross-surface chat events so no button inside a pop-out is ever dead.
  useEffect(() => onAppRequest((kind, payload) => {
    if (kind === 'leave-chat') {
      if (payload?.chatId === activeChatId) closeWindow()
      return
    }
    if (kind === 'open-chat' && payload?.chatId) {
      if (payload.session) ensureChat(payload.session)
      if (payload.draft) composerDrafts.write(payload.chatId, carryAppDraft(composerDrafts.read(payload.chatId), payload.draft))
      for (const item of payload.attachments ?? []) addAttachment(item, payload.chatId)
      setActiveChatId(payload.chatId)
      return
    }
    forwardChatWindowAction(kind, payload ?? {}).catch(() => {})
  }), [ensureChat, activeChatId, closeWindow])

  useEffect(() => onPopup((name, options) => {
    forwardChatWindowAction('popup', { name, options }).catch(() => {})
  }), [])

  useEffect(() => onBrowserRequest((request) => {
    forwardChatWindowAction('browser', request ?? {}).catch(() => {})
  }), [])

  useEffect(() => onBesideRequest(({ chat: targetId }) => {
    if (!targetId) return
    const target = (sessions ?? []).find((s) => s.id === targetId)
    openChatWindow(targetId, { title: target?.title ?? null }).catch(() => {})
  }), [sessions])

  // Keyboard shortcuts that belong to a standalone chat window.
  useShortcut('close-pane', () => {
    closeWindow()
  }, true)
  useShortcut('archive', () => {
    if (!chat) return false
    archiveThisChat()
  }, Boolean(chat))

  // The window's own ways out, over the chat's menu. Without a chat to open one,
  // they stand alone.
  const windowRows = [
    { label: 'Open in main window', icon: <ArrowSquareIn size={14} aria-hidden="true" />, onSelect: dockToMain },
    { label: 'Show main window', icon: <AppWindow size={14} aria-hidden="true" />, onSelect: revealMain },
  ]
  const openActions = (anchor) => {
    const closed = () => setMenuAnchor(null)
    if (menuAnchor && !chat) return closed()
    const own = { anchor, anchorAlign: 'left', label: 'Conversation actions', before: windowRows, onClose: closed }
    const opening = !menuAnchor
    openChatMenu(activeChatId, own)
    return setMenuAnchor(opening ? anchor : null)
  }

  const onContextMenu = (e) => {
    const field = textFieldOf(e.target)
    if (!field) {
      e.preventDefault()
      return
    }
    e.preventDefault()
    setTextMenu({ x: e.clientX, y: e.clientY, el: field })
  }

  const showDaemonScreen = !everConnected && (
    connection.state === 'waiting-daemon'
    || connection.state === 'connecting'
    || connection.state === 'error'
    || (hasTauri && connection.state === 'new')
  )
  const waitingForChat = !chat && !sessionsAnswered && connection.state !== 'error'
  const folderHint = chat?.workspace ? folderName(chat.workspace) : null
  const branchHint = popoutActionsRef.current?.gitPlace?.branch ?? null
  const metaHint = [folderHint, branchHint, accountName].filter(Boolean).join(' · ')

  return (
    <TeamsContext.Provider value={teamsForChats}><PhoneLayoutContext.Provider value={false}>
      <div
        className={`cw-frame${maximized ? ' is-maximized' : ''}${MAC ? ' is-mac' : ''}`}
        onContextMenu={onContextMenu}
      >
        <header className={MAC ? 'cw-bar is-mac' : 'cw-bar'} data-tauri-drag-region>
          <div className="cw-left" data-tauri-drag-region>
            {showDot && <span className={`cw-dot cw-dot--${liveStatus}`} aria-hidden="true" />}
            <span
              className="cw-title pv"
              dir="auto"
              title={privacy ? undefined : displayTitle}
              data-tauri-drag-region
            >
              {displayTitle}
            </span>
            <button
              type="button"
              className="cw-more"
              aria-label="Conversation actions"
              title="Conversation actions"
              aria-haspopup="menu"
              aria-expanded={Boolean(menuAnchor)}
              onClick={(e) => openActions(e.currentTarget)}
            >
              <DotsThree size={18} weight="bold" aria-hidden="true" />
            </button>
            {metaHint && !privacy && (
              <span className="cw-meta-hint pv" data-tauri-drag-region>
                {metaHint}
              </span>
            )}
          </div>

          <div className="cw-right">
            <div ref={setToolsSlot} className="cw-team" />
            <div className="cw-tools">
              <button
                type="button"
                className="cw-tool"
                aria-label="Open in main window"
                title="Open in main window"
                onClick={dockToMain}
              >
                <ArrowSquareIn size={15} aria-hidden="true" />
              </button>
              <button
                type="button"
                className={`cw-tool${pinned ? ' is-pinned' : ''}`}
                aria-label={pinned ? 'Unpin from top' : 'Pin on top'}
                aria-pressed={pinned}
                title={pinned ? 'Unpin from top' : 'Pin on top'}
                onClick={togglePin}
              >
                <PushPin size={15} weight={pinned ? 'fill' : 'regular'} aria-hidden="true" />
              </button>
            </div>
            {!MAC && (
              <>
                <span className="cw-sep" aria-hidden="true" />
                <div className="tb-controls">
                  <button type="button" className="tb-btn" onClick={windowAction('minimize')} title="Minimize" aria-label="Minimize">
                    <CaptionGlyph kind="minimize" />
                  </button>
                  <button
                    type="button"
                    className="tb-btn"
                    onClick={windowAction('toggleMaximize')}
                    title={maximized ? 'Restore' : 'Maximize'}
                    aria-label={maximized ? 'Restore' : 'Maximize'}
                  >
                    <CaptionGlyph kind={maximized ? 'restore' : 'maximize'} />
                  </button>
                  <button type="button" className="tb-btn tb-close" onClick={windowAction('close')} title="Close" aria-label="Close">
                    <CaptionGlyph kind="close" />
                  </button>
                </div>
              </>
            )}
          </div>
        </header>

        <main className="cw-body">
          {showDaemonScreen ? (
            <DaemonStatus onManualConnect={revealMain} />
          ) : waitingForChat ? (
            <div className="cw-state">
              <LoadingIndicator label="Opening your chat" />
            </div>
          ) : chat ? (
            <ViewBoundary key={chat.id} onNewChat={revealMain}>
              <ComponentBoundary label="Chat">
                <StaleNotice stale={Boolean(reconnecting?.[chat.id])} after={4000} onRetry={() => refreshChat(chat.id)} />
                <ChatView
                  key={chat.id}
                  chat={chat}
                  focused
                  popoutHeader
                  popoutActionsRef={popoutActionsRef}
                  toolsSlot={toolsSlot}
                  onAccountName={setAccountName}
                  onRename={openRename}
                />
              </ComponentBoundary>
            </ViewBoundary>
          ) : (
            <div className="cw-state">
              <p>This conversation is no longer in this workspace.</p>
              <div className="cw-state-actions">
                <button type="button" className="cw-state-btn" onClick={revealMain}>
                  <AppWindow size={14} aria-hidden="true" />
                  Show main window
                </button>
                <button type="button" className="cw-state-btn" onClick={closeWindow}>
                  Close window
                </button>
              </div>
              {connection.state === 'error' && (
                <button type="button" className="cw-state-btn" onClick={retryDaemon}>
                  Retry connection
                </button>
              )}
            </div>
          )}
        </main>

        {menuAnchor && !chat && (
          <ContextMenu
            anchor={menuAnchor}
            anchorAlign="left"
            compact
            label="Conversation actions"
            items={windowRows}
            onClose={() => setMenuAnchor(null)}
          />
        )}
        {textMenu && (
          <ContextMenu
            x={textMenu.x}
            y={textMenu.y}
            items={textMenuItems(textMenu.el)}
            onClose={() => setTextMenu(null)}
          />
        )}
        {renaming && (
          <RenameChatModal
            title={chat?.title ?? session?.title ?? renaming.title}
            original={renaming.original}
            chat={chat ?? session}
            synced={renaming.synced}
            onClose={() => setRenaming(null)}
            onRename={(next) => renameTo(renaming.id, next)}
          />
        )}
      </div>
    </PhoneLayoutContext.Provider></TeamsContext.Provider>
  )
}

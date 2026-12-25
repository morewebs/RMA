import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import {
  AppWindow,
  Archive,
  ArrowClockwise,
  ArrowCounterClockwise,
  ArrowSquareIn,
  ChatCircleText,
  CloudArrowUp,
  Copy,
  DotsThree,
  Info,
  ListDashes,
  PencilSimple,
  PushPin,
  Trash,
  UserCircle,
} from '@phosphor-icons/react'
import { getCurrentWindow } from '@tauri-apps/api/window'
import ComponentBoundary from './ComponentBoundary.jsx'
import ChatView from './ChatView.jsx'
import ChangesModal, { openChanges } from './ChangesModal.jsx'
import ContextMenu from './ContextMenu.jsx'
import DaemonStatus from './DaemonStatus.jsx'
import LoadingIndicator from './LoadingIndicator.jsx'
import RenameChatModal from './RenameChatModal.jsx'
import ViewBoundary from './ViewBoundary.jsx'
import { onAppRequest } from './app-requests.js'
import { onBrowserRequest } from './browser-placement.js'
import { fileChanges } from './changes.js'
import { folderName } from './chat-header.js'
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
import { composerDrafts } from './composer-drafts.js'
import { isMac, useShortcut } from './keyboard.jsx'
import { PhoneLayoutContext } from './phone-layout.js'
import { hasTauri, isMobile } from './platform.js'
import { onPopup } from './popups.js'
import { usePrivacyMode } from './privacy.js'
import { overlayStale, shownTitle } from './rename-chat.js'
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
  } = useConsole()
  const privacy = usePrivacyMode()
  const [activeChatId, setActiveChatId] = useState(initialChatId)
  // The main window stays quiet about a chat this one has in front of the person.
  useLookingPresence(activeChatId ?? '')
  const [pinned, setPinned] = useState(false)
  const [maximized, setMaximized] = useState(false)
  const [sideChatOpen, setSideChatOpen] = useState(false)
  const [menuAnchor, setMenuAnchor] = useState(null)
  const [menuItems, setMenuItems] = useState([])
  const [textMenu, setTextMenu] = useState(null)
  const [renaming, setRenaming] = useState(null)
  const [renamed, setRenamed] = useState({})
  const [everConnected, setEverConnected] = useState(false)
  const popoutActionsRef = useRef(null)
  const [teamSlot, setTeamSlot] = useState(null)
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
    if (overlayStale(renamed[activeChatId]?.stamp ?? null, known)) {
      setRenamed((current) => {
        const next = { ...current }
        delete next[activeChatId]
        return next
      })
    }
  }, [activeChatId, chat?.updated_at, session?.updated_at, renamed])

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

  const changesCount = useMemo(
    () => (chat ? fileChanges(chat.timeline).files.length : 0),
    [chat],
  )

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
    if (kind === 'open-chat' && payload?.chatId) {
      if (payload.session) ensureChat(payload.session)
      if (typeof payload.draft === 'string') composerDrafts.write(payload.chatId, payload.draft)
      setSideChatOpen(false)
      setActiveChatId(payload.chatId)
      return
    }
    forwardChatWindowAction(kind, payload ?? {}).catch(() => {})
  }), [ensureChat])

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

  // Build overflow menu items on open so indices stay fixed while navigating.
  const openOverflowMenu = (anchorEl) => {
    if (menuAnchor) {
      setMenuAnchor(null)
      return
    }
    const bridge = popoutActionsRef.current
    const rights = bridge?.rights ?? {}
    const items = [
      {
        label: 'Open in main window',
        icon: <ArrowSquareIn size={14} aria-hidden="true" />,
        onSelect: dockToMain,
      },
      {
        label: 'Show main window',
        icon: <AppWindow size={14} aria-hidden="true" />,
        onSelect: revealMain,
      },
      ...(chat
        ? [
            { divider: true },
            {
              label: 'Refresh chat',
              icon: <ArrowClockwise size={14} aria-hidden="true" />,
              disabled: !bridge?.refresh,
              onSelect: bridge?.refresh,
            },
            {
              label: 'Rename',
              icon: <PencilSimple size={14} aria-hidden="true" />,
              onSelect: openRename,
            },
            {
              label: changesCount > 0 ? `Changes in this chat (${changesCount})` : 'Changes in this chat',
              icon: <ListDashes size={14} aria-hidden="true" />,
              disabled: changesCount === 0,
              onSelect: () => openChanges(chat.id),
            },
            {
              label: sideChatOpen ? 'Close side chat (/btw)' : 'Side chat (/btw)',
              icon: <ChatCircleText size={14} aria-hidden="true" />,
              onSelect: () => setSideChatOpen((open) => !open),
            },
            ...(bridge?.canRevert && bridge.openRevert
              ? [
                  {
                    label: 'Revert turn',
                    icon: <ArrowCounterClockwise size={14} aria-hidden="true" />,
                    onSelect: bridge.openRevert,
                  },
                ]
              : []),
            { divider: true },
            {
              label: 'Copy conversation',
              icon: <Copy size={14} aria-hidden="true" />,
              disabled: !bridge?.cleanCopyable,
              onSelect: () => bridge?.copyClean?.(),
            },
            {
              label: 'Copy with tool output',
              icon: <Copy size={14} aria-hidden="true" />,
              disabled: !bridge?.copyable,
              onSelect: () => bridge?.copy?.(),
            },
            {
              label: 'Details',
              icon: <Info size={14} aria-hidden="true" />,
              onSelect: () => bridge?.openDetails?.(),
            },
            ...(rights.account && bridge?.openAccount
              ? [
                  {
                    label: bridge.accountDisconnected ? 'Reconnect App account' : 'Manage App account',
                    icon: <UserCircle size={14} aria-hidden="true" />,
                    onSelect: bridge.openAccount,
                  },
                ]
              : []),
            { divider: true },
            ...(rights.sync
              ? [
                  {
                    label: 'Sync to Cloud',
                    icon: <CloudArrowUp size={14} aria-hidden="true" />,
                    onSelect: () => bridge?.askSync?.(),
                  },
                ]
              : []),
            {
              label: 'Archive',
              icon: <Archive size={14} aria-hidden="true" />,
              onSelect: archiveThisChat,
            },
            ...(rights.delete
              ? [
                  {
                    label: 'Delete chat',
                    icon: <Trash size={14} aria-hidden="true" />,
                    danger: true,
                    onSelect: () => bridge?.askDelete?.(),
                  },
                ]
              : []),
          ]
        : []),
    ]
    setMenuItems(items)
    setMenuAnchor(anchorEl)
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
    <PhoneLayoutContext.Provider value={false}>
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
              onClick={(e) => openOverflowMenu(e.currentTarget)}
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
            <div ref={setTeamSlot} className="cw-team" />
            <div className="cw-tools">
              {chat && (
                <button
                  type="button"
                  className="cw-tool"
                  disabled={changesCount === 0}
                  aria-label="Changes in this chat"
                  title={
                    changesCount > 0
                      ? `Changes in this chat (${changesCount} ${changesCount === 1 ? 'file' : 'files'})`
                      : 'No file changes reported yet'
                  }
                  onClick={() => openChanges(chat.id)}
                >
                  <ListDashes size={15} aria-hidden="true" />
                  {changesCount > 0 && <span className="cw-tool-dot" aria-hidden="true" />}
                </button>
              )}
              {chat && (
                <button
                  type="button"
                  className={`cw-tool${sideChatOpen ? ' is-active' : ''}`}
                  aria-label="Side chat"
                  aria-pressed={sideChatOpen}
                  title={sideChatOpen ? 'Close /btw side chat' : 'Open /btw side chat'}
                  onClick={() => setSideChatOpen((open) => !open)}
                >
                  <ChatCircleText size={15} aria-hidden="true" />
                </button>
              )}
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
                  sideChatOpen={sideChatOpen}
                  onSideChatOpenChange={setSideChatOpen}
                  popoutActionsRef={popoutActionsRef}
                  teamSlot={teamSlot}
                  onAccountName={setAccountName}
                  onRename={openRename}
                  onOpenPlugins={() => forwardChatWindowAction('view', { id: 'plugins' }).catch(() => {})}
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

        {menuAnchor && (
          <ContextMenu
            anchor={menuAnchor}
            anchorAlign="left"
            compact
            label="Conversation actions"
            items={menuItems}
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
            synced={renaming.synced}
            onClose={() => setRenaming(null)}
            onRename={(next) => renameTo(renaming.id, next)}
          />
        )}
        {chat && <ChangesModal chat={chat} />}
      </div>
    </PhoneLayoutContext.Provider>
  )
}

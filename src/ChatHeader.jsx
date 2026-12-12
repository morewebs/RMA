import { useState } from 'react'
import {
  ArrowClockwise, ArrowSquareOut, ArrowUUpLeft, ChatCircleText, CloudArrowUp, Copy, DotsThree, FolderSimple, GitBranch, Info,
  PencilSimple, Trash, UserCircle,
} from '@phosphor-icons/react'
import ContextMenu from './ContextMenu.jsx'
import { chatRights, menuItems, metaItems, notices } from './chat-header.js'
import { canCopyChat } from './chat-markdown.js'
import { isMobile } from './platform.js'
import { usePrivacyMode } from './privacy.js'
import { chatTitle } from './shape.js'
import './chathead.css'

const MENU_ICONS = {
  popout: ArrowSquareOut, rename: PencilSimple, copy: Copy, 'copy-clean': Copy, details: Info, account: UserCircle,
  sync: CloudArrowUp, delete: Trash,
}

function MetaItem({ item, privacy }) {
  const { kind, label, title, state, device } = item
  const Icon = kind === 'folder' ? FolderSimple : kind === 'branch' ? GitBranch : null
  return (
    <span className={`ch-meta-item ch-meta-${kind}${device ? ' has-device' : ''}`} title={privacy ? undefined : title}>
      {Icon && <Icon size={13} aria-hidden="true" />}
      {state && <span className={`ch-dot ch-dot--${state}`} aria-hidden="true" />}
      <span className={`ch-meta-text${Icon ? ' pv' : ''}`}>
        {label}{device && <> on <span className="pv">{device}</span></>}
      </span>
    </span>
  )
}

export default function ChatHeader({
  chat, app, device, gitPlace, access, web, paired = false, cloudReady, accountDisconnected,
  onRename, onDetails, onCopy, onCopyClean, onAccount,
  onRefresh, canRefresh, refreshing,
  onSync, onDelete, onMakeMachine, error, onClearError,
  onRevert = null, onSideChat = null, sideChatOpen = false,
  onPopOut = null, noticesOnly = false, actionBridgeRef = null,
}) {
  const privacy = usePrivacyMode()
  const [anchor, setAnchor] = useState(null)
  const [confirmation, setConfirmation] = useState(null)
  const [pendingNotice, setPendingNotice] = useState(null)
  const title = chatTitle(chat)
  const rights = chatRights(chat, {
    access, web, paired, cloudReady, canRename: onRename, canManageAccount: onAccount, canPopOut: onPopOut,
  })
  const ask = (kind) => {
    onClearError()
    setConfirmation(kind)
  }
  if (actionBridgeRef) {
    actionBridgeRef.current = {
      askSync: () => ask('sync'),
      askDelete: () => ask('delete'),
    }
  }
  const actions = {
    popout: onPopOut, rename: onRename, copy: onCopy, 'copy-clean': onCopyClean, details: onDetails, account: onAccount,
    sync: () => ask('sync'), delete: () => ask('delete'),
  }
  const noticeActions = { machine: onMakeMachine, sync: onSync, delete: onDelete }
  const runNotice = async (kind) => {
    if (pendingNotice) return
    setPendingNotice(kind)
    try {
      // Keep the question and the retry target in place when the call fails.
      if (await noticeActions[kind]()) setConfirmation((current) => current === kind ? null : current)
    } finally {
      setPendingNotice(null)
    }
  }

  const activeNotices = notices(chat, rights, { confirmation, error })
  const noticeRows = activeNotices.map(({ kind, text, details, action, cancel }) => (
    <div key={kind} className={`ch-notice ch-notice--${kind}`}>
      <span className={kind === 'error' ? 'pv' : undefined}
        role={kind === 'error' ? 'alert' : action || kind === 'failure' ? 'status' : undefined}>{text}</span>
      {details && (
        <details className="ch-failure-details">
          <summary>Error details</summary>
          <pre className="pv">{details}</pre>
        </details>
      )}
      {kind === 'machine' ? (
        <button type="button" className="ch-action" disabled={Boolean(pendingNotice)} onClick={() => runNotice(kind)}>
          <span>Let <span className="pv">{device}</span> run chats</span>
        </button>
      ) : action && (
        <div className="ch-notice-actions">
          <button type="button" className="ch-action" disabled={Boolean(pendingNotice)} onClick={() => ask(null)}>{cancel}</button>
          <button type="button" className={`ch-action${kind === 'delete' ? ' ch-danger' : ''}`}
            disabled={Boolean(pendingNotice)} onClick={() => runNotice(kind)}>{action}</button>
        </div>
      )}
    </div>
  ))

  if (noticesOnly) {
    if (activeNotices.length === 0) return null
    return <div className="ch ch--notices-only">{noticeRows}</div>
  }

  return (
    <header className="ch">
      <h1 className="ch-title">
        {onRename ? (
          <button type="button" className="ch-title-button" onClick={onRename}
            title={privacy ? 'Rename chat' : title}>
            <span className="ch-title-text pv">{title}</span>
            <PencilSimple size={13} aria-hidden="true" />
          </button>
        ) : <span className="ch-title-text pv" title={privacy ? undefined : title}>{title}</span>}
      </h1>
      <div className="ch-meta">
        {metaItems(chat, { app, device, gitPlace }).map((item) => (
          <MetaItem key={item.kind} item={item} privacy={privacy} />
        ))}
      </div>
      <div className="ch-actions">
        {!isMobile && (
          <button type="button" className="ch-action ch-more" aria-label="Refresh chat"
            title={refreshing ? 'Refreshing chat…' : 'Refresh chat'}
            aria-busy={refreshing} aria-disabled={!canRefresh || refreshing} onClick={onRefresh}>
            <ArrowClockwise size={16} aria-hidden="true" />
          </button>
        )}
        {onPopOut && (
          <button
            type="button"
            className="ch-action ch-more"
            aria-label="Open in new window"
            title="Open in new window"
            onClick={onPopOut}
          >
            <ArrowSquareOut size={16} aria-hidden="true" />
          </button>
        )}
        {onSideChat && (
          <button
            type="button"
            className={`ch-action ch-more${sideChatOpen ? ' is-active' : ''}`}
            aria-label="Side chat"
            aria-pressed={Boolean(sideChatOpen)}
            title="Open /btw side chat"
            onClick={onSideChat}
          >
            <ChatCircleText size={16} aria-hidden="true" />
          </button>
        )}
        {!isMobile && onRevert && (
          <button
            type="button"
            className="ch-action ch-more"
            aria-label="Revert turn"
            title="Revert files to a recorded turn snapshot"
            onClick={onRevert}
          >
            <ArrowUUpLeft size={20} aria-hidden="true" />
          </button>
        )}
        <button type="button" className="ch-action ch-more" aria-label="Chat actions" title="Chat actions"
          aria-haspopup="menu" aria-expanded={Boolean(anchor)}
          onClick={(event) => setAnchor(anchor ? null : event.currentTarget)}>
          <DotsThree size={20} weight="bold" aria-hidden="true" />
        </button>
      </div>
      {noticeRows}
      {anchor && (
        <ContextMenu anchor={anchor} label="Chat actions" compact={!isMobile} onClose={() => setAnchor(null)}
          items={[
            ...(isMobile ? [
              ...(onRefresh ? [{
                label: refreshing ? 'Refreshing chat…' : 'Refresh chat',
                icon: <ArrowClockwise size={16} aria-hidden="true" />,
                disabled: !canRefresh || refreshing,
                onSelect: onRefresh,
              }] : []),
              ...(onRevert ? [{
                label: 'Revert turn',
                icon: <ArrowUUpLeft size={16} aria-hidden="true" />,
                onSelect: onRevert,
              }] : []),
              ...(onRefresh || onRevert ? [{ divider: true }] : []),
            ] : []),
            ...menuItems(rights, {
              copyable: canCopyChat(chat),
              cleanCopyable: canCopyChat(chat, { conversationOnly: true }),
              accountDisconnected,
            }).map((item) => {
              if (item.divider) return item
              const Icon = MENU_ICONS[item.id]
              return { ...item, icon: <Icon size={14} aria-hidden="true" />, onSelect: actions[item.id] }
            }),
          ]}
        />
      )}
    </header>
  )
}

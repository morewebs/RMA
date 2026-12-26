import { useContext, useState } from 'react'
import { createPortal } from 'react-dom'
import {
  ArrowClockwise, ArrowSquareOut, ArrowUUpLeft, ChatCircleText, CloudArrowUp, Copy, DotsThree, FolderSimple, GitBranch, Info,
  PencilSimple, Trash, UserCircle,
} from '@phosphor-icons/react'
import ChatTitle from './ChatTitle.jsx'
import ContextMenu from './ContextMenu.jsx'
import RuleLink from './RuleLink.jsx'
import { HarnessMark } from './brand-marks.jsx'
import { chatRights, menuItems, metaItems, notices } from './chat-header.js'
import { canCopyChat } from './chat-markdown.js'
import { PaneSlotContext } from './pane-chrome.js'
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
  const Icon = kind === 'folder' ? FolderSimple : kind === 'branch' ? GitBranch : kind === 'account' ? UserCircle : null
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

/// The chat's one header row. On its own it is a row above the conversation:
/// the App's mark, the name (edited in place), where the chat runs, the workers
/// button and the actions. In a split the pane's bar already says the name, so
/// the rest goes into that bar and only notices stay here. A phone keeps the
/// name and the details on two rows (`stacked`).
export default function ChatHeader({
  chat, app, device, gitPlace, account = null, access, web, paired = false, cloudReady, accountDisconnected,
  onRename, onRetitle = null, onDetails, onCopy, onCopyClean, onAccount,
  onRefresh, canRefresh, refreshing,
  onSync, onDelete, onMakeMachine, error, onClearError,
  onRevert = null, onSideChat = null, sideChatOpen = false,
  onPopOut = null, noticesOnly = false, actionBridgeRef = null,
  team = null, teamSlot = null, stacked = false,
}) {
  const paneSlot = useContext(PaneSlotContext)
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
    return <>
      {teamSlot && createPortal(team, teamSlot)}
      {activeNotices.length > 0 && <div className="ch ch--notices-only">{noticeRows}</div>}
    </>
  }

  const inPane = paneSlot !== undefined
  // The bar of a pane says the project and the status itself. The App has its
  // mark beside the name, so its word is only needed to say where it runs.
  const details = metaItems(chat, { app, device, gitPlace, account }).filter(({ kind }) => stacked || kind === 'account'
    || (kind === 'app' ? Boolean(device) : !inPane || kind === 'branch'))
  const meta = (
    <div className="ch-meta">
      {details.map((item) => <MetaItem key={item.kind} item={item} privacy={privacy} />)}
      <RuleLink chatId={chat.id} />
    </div>
  )

  const actionButtons = (
    <div className="ch-actions">
      {team}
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
      <button type="button" className="ch-action ch-more" aria-label="Chat actions" title="Chat actions"
        aria-haspopup="menu" aria-expanded={Boolean(anchor)}
        onClick={(event) => setAnchor(anchor ? null : event.currentTarget)}>
        <DotsThree size={20} weight="bold" aria-hidden="true" />
      </button>
    </div>
  )
  const menu = anchor && (
    <ContextMenu anchor={anchor} label="Chat actions" compact={!isMobile} onClose={() => setAnchor(null)}
      items={[
        ...(onRefresh ? [{
          label: refreshing ? 'Refreshing chat…' : 'Refresh chat',
          icon: <ArrowClockwise size={isMobile ? 16 : 14} aria-hidden="true" />,
          disabled: !canRefresh || refreshing,
          onSelect: onRefresh,
        }] : []),
        ...(onRevert ? [{
          label: 'Revert turn',
          icon: <ArrowUUpLeft size={isMobile ? 16 : 14} aria-hidden="true" />,
          onSelect: onRevert,
        }] : []),
        ...(onRefresh || onRevert ? [{ divider: true }] : []),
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
  )

  if (inPane) {
    return <>
      {paneSlot && createPortal(<>{meta}{actionButtons}</>, paneSlot)}
      {activeNotices.length > 0 && <div className="ch ch--notices-only">{noticeRows}</div>}
      {menu}
    </>
  }

  return (
    <header className={`ch${stacked ? ' ch--stacked' : ''}`}>
      <h1 className="ch-title">
        {!stacked && <HarnessMark harness={chat.harness} size={16} />}
        {stacked && onRename ? (
          <button type="button" className="ch-title-button" onClick={onRename}
            title={privacy ? 'Rename chat' : title}>
            <span className="ch-title-text pv">{title}</span>
            <PencilSimple size={13} aria-hidden="true" />
          </button>
        ) : <ChatTitle title={title} onRename={stacked ? null : onRetitle} privacy={privacy} />}
      </h1>
      {meta}
      {actionButtons}
      {noticeRows}
      {menu}
    </header>
  )
}

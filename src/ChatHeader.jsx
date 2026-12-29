import { useContext, useEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { DotsThree, FolderSimple, GitBranch, PencilSimple, UserCircle, UsersThree } from '@phosphor-icons/react'
import { chatMenuItems } from './ChatMenu.jsx'
import ChatTitle from './ChatTitle.jsx'
import ContextMenu from './ContextMenu.jsx'
import { ContextMeter, readContext } from './context-card.jsx'
import RuleLink from './RuleLink.jsx'
import { HarnessMark } from './brand-marks.jsx'
import { requestApp } from './app-requests.js'
import { chatRights, metaItems, notices } from './chat-header.js'
import { hostChatMenu } from './chat-menu-host.js'
import { aroundMenu, newTitleRow } from './chat-menu.js'
import { canCopyChat } from './chat-markdown.js'
import { useKeyLabel } from './keyboard.jsx'
import { PaneSlotContext } from './pane-chrome.js'
import { usePhoneHeader } from './phone/PhoneHeader.jsx'
import { isMobile } from './platform.js'
import { usePrivacyMode } from './privacy.js'
import { chatTitle } from './shape.js'
import { useConsole } from './state/console.jsx'
import { useDeleteChat } from './useDeleteChat.jsx'
import { useMoveChat } from './useMoveChat.jsx'
import { useChatShare, useShareChat } from './useShareChat.jsx'
import './chathead.css'

function MetaItem({ item, privacy }) {
  const { kind, label, title, state, device } = item
  const Icon = kind === 'folder' ? FolderSimple : kind === 'branch' ? GitBranch : kind === 'account' ? UserCircle : kind === 'shared' ? UsersThree : null
  return (
    <span className={`ch-meta-item ch-meta-${kind}${device ? ' has-device' : ''}`} title={privacy ? undefined : title}>
      {Icon && <Icon size={13} aria-hidden="true" />}
      {state && <span className={`ch-dot ch-dot--${state}`} aria-hidden="true" />}
      <span className={`ch-meta-text${Icon || kind === 'machine' ? ' pv' : ''}`}>
        {label}{device && <> on <span className="pv">{device}</span></>}
      </span>
    </span>
  )
}

/// The chat's one header row. On its own it is a row above the conversation:
/// the App's mark, the name (edited in place), where the chat runs, the
/// `tools` and the actions. In a split the pane's bar already says the name, so
/// the rest goes into that bar and only notices stay here. A phone keeps the
/// name and the details on two rows (`stacked`). A separate window and Bots
/// have a bar of their own (`noticesOnly`): the tools go into its slot.
///
/// The chat's menu lives here and nowhere else; the rest of the app opens it
/// through chat-menu-host.js. `ofBot` leaves out what Bots decides for a chat.
export default function ChatHeader({
  chat, app, device, gitPlace, account = null, access, web, paired = false, cloudReady, accountDisconnected,
  onRename, onRetitle = null, onNewTitle = null, onDetails, onCopy, onCopyClean, onAccount,
  onRefresh, canRefresh, refreshing,
  onSync, onControl, onMakeMachine, error, onClearError,
  onRevert = null, onPopOut = null, ofBot = false, noticesOnly = false,
  tools = null, toolsSlot = null, stacked = false, context = null, onContext = null,
}) {
  const paneSlot = useContext(PaneSlotContext)
  const phoneHeader = usePhoneHeader()
  const privacy = usePrivacyMode()
  // Where the menu is open: { anchor } or { x, y }, and the opener's own rows.
  const [menuAt, setMenuAt] = useState(null)
  const [confirmation, setConfirmation] = useState(null)
  const [pendingNotice, setPendingNotice] = useState(null)
  const { archived, setChatArchived, titling } = useConsole()
  const move = useMoveChat()
  const deletion = useDeleteChat()
  const sharing = useShareChat()
  const archiveKey = useKeyLabel('archive')
  const title = chatTitle(chat)
  const writing = Boolean(titling?.has(chat.id))
  const contextFacts = context && readContext(context)
  const rights = chatRights(chat, {
    access, web, paired, cloudReady, canRename: onRename, canNewTitle: onNewTitle, canManageAccount: onAccount, canPopOut: onPopOut, ofBot,
  })
  const canShare = sharing.allowed(chat, rights.share)
  const shared = useChatShare(chat, canShare)
  const ask = (kind) => {
    onClearError()
    setConfirmation(kind)
  }
  const isArchived = Boolean(archived?.has(chat.id))
  const archive = () => onControl(async () => {
    const done = await setChatArchived(chat.id, !isArchived)
    if (done !== false && !isArchived) requestApp('leave-chat', { chatId: chat.id })
  })
  const copyTitle = () => onControl(async () => {
    if (!navigator.clipboard?.writeText) throw new Error('Could not copy: this window has no clipboard.')
    await navigator.clipboard.writeText(title)
  })
  const movable = { id: chat.id, title, workspace: chat.workspace ?? null, executor: chat.executor ?? null }
  const actions = {
    popout: rights.popout && { onSelect: onPopOut },
    rename: rights.rename && { onSelect: onRename },
    'new-title': rights.newTitle && newTitleRow(writing, onNewTitle),
    move: rights.move && move.menuItem(movable),
    refresh: onRefresh && { label: refreshing ? 'Refreshing chat…' : 'Refresh chat', disabled: !canRefresh || refreshing, onSelect: onRefresh },
    revert: onRevert && { onSelect: onRevert },
    'copy-clean': { disabled: !canCopyChat(chat, { conversationOnly: true }), onSelect: onCopyClean },
    copy: { disabled: !canCopyChat(chat), onSelect: onCopy },
    'copy-title': { onSelect: copyTitle },
    context: contextFacts && { hint: contextFacts.known && contextFacts.limit ? `${contextFacts.pct}% used` : undefined, onSelect: onContext },
    details: { onSelect: onDetails },
    account: rights.account && { label: accountDisconnected ? 'Reconnect App account' : 'Manage App account', onSelect: onAccount },
    share: canShare && {
      ...(shared ? { label: 'Sharing...' } : {}),
      onSelect: () => sharing.ask({ id: chat.id, title, executor: chat.executor, harness: chat.harness }),
    },
    sync: rights.sync && { onSelect: () => ask('sync') },
    archive: rights.archive && { label: isArchived ? 'Unarchive' : 'Archive', hint: archiveKey, onSelect: archive },
    delete: rights.delete && { onSelect: () => deletion.ask({ id: chat.id, title, harness: chat.harness, status: chat.status, executor: chat.executor }) },
  }
  const closeMenu = () => {
    setMenuAt(null)
    menuAt?.onClose?.()
  }
  const openMenu = (at) => {
    const pressedAgain = at.anchor && at.anchor === menuAt?.anchor
    if (menuAt) closeMenu()
    if (pressedAgain) return
    // A chat on another machine moves among that machine's projects: they are
    // asked for now, so the list has them by the time it opens.
    if (rights.move) move.prepare(movable)
    setMenuAt(at)
  }
  const host = useRef(null)
  host.current = { open: openMenu, actions: () => actions }
  useEffect(() => hostChatMenu(chat.id, {
    open: (at) => host.current.open(at),
    actions: () => host.current.actions(),
  }), [chat.id])

  const noticeActions = { machine: onMakeMachine, sync: onSync }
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

  const activeNotices = notices(chat, rights, { app, confirmation, error })
  const noticeRows = activeNotices.map(({ kind, text, details, open, action, cancel }) => (
    <div key={kind} className={`ch-notice ch-notice--${kind}`}>
      <span className={kind === 'error' ? 'pv' : undefined}
        role={kind === 'error' ? 'alert' : action || kind === 'failure' ? 'status' : undefined}>{text}</span>
      {details && (
        <details className="ch-failure-details" open={open}>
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
          <button type="button" className="ch-action"
            disabled={Boolean(pendingNotice)} onClick={() => runNotice(kind)}>{action}</button>
        </div>
      )}
    </div>
  ))

  const overlays = <>
    {menuAt && (
      <ContextMenu x={menuAt.x} y={menuAt.y} anchor={menuAt.anchor} anchorAlign={menuAt.anchorAlign} label={menuAt.label ?? 'Chat actions'}
        compact={!isMobile} onClose={closeMenu}
        items={aroundMenu(menuAt.before ?? [], chatMenuItems(actions), menuAt.after)} />
    )}
    {move.modal}
    {deletion.modal}
    {sharing.modal}
  </>

  if (noticesOnly) {
    return <>
      {toolsSlot && createPortal(tools, toolsSlot)}
      {activeNotices.length > 0 && <div className="ch ch--notices-only">{noticeRows}</div>}
      {overlays}
    </>
  }

  const inPane = paneSlot !== undefined
  // The bar of a pane says the project and the status itself. The App has its
  // mark beside the name, so its word is only needed to say where it runs.
  const details = metaItems(chat, { app, device, gitPlace, account, shared, away: access === 'offline' || access === 'cut-off' }).filter(({ kind }) => stacked || kind === 'account' || kind === 'shared'
    || (kind === 'app' ? Boolean(device) : !inPane || kind === 'branch'))
  // A phone's one line has no room for the App's word beside its machine, and
  // the message box shows the App anyway. A shared chat says so before its branch.
  const shown = stacked && phoneHeader
    ? details.filter(({ kind }) => !shared || kind !== 'branch').map((item) => (item.kind === 'app' && item.device ? { kind: 'machine', label: item.device, title: item.title }
      : item.kind === 'shared' ? { ...item, label: item.brief } : item))
    : details
  const meta = (
    <div className="ch-meta">
      {shown.map((item) => <MetaItem key={item.kind} item={item} privacy={privacy} />)}
      <RuleLink chatId={chat.id} />
    </div>
  )

  const actionButtons = (
    <div className="ch-actions">
      {tools}
      <button type="button" className="ch-action ch-more" aria-label="Chat actions" title="Chat actions"
        aria-haspopup="menu" aria-expanded={Boolean(menuAt?.anchor)}
        onClick={(event) => openMenu({ anchor: event.currentTarget })}>
        <DotsThree size={20} weight="bold" aria-hidden="true" />
      </button>
    </div>
  )

  // A phone has one header, and the chat on screen fills it in.
  if (stacked && phoneHeader) {
    return <>
      {createPortal((
        <div className="ph-chat">
          <button type="button" className="ph-chat-name pv" dir="auto" data-titling={writing || undefined} aria-haspopup="menu" aria-label={`${title}, chat actions`}
            onClick={(event) => openMenu({ anchor: event.currentTarget })}>{title}</button>
          <div className="ph-chat-line">
            {meta}
            {contextFacts?.known && (
              <span className="ph-context" data-level={contextFacts.level} role="img" aria-label={contextFacts.label}>
                <ContextMeter facts={contextFacts} />
              </span>
            )}
          </div>
        </div>
      ), phoneHeader.title)}
      {createPortal(tools, phoneHeader.actions)}
      {activeNotices.length > 0 && <div className="ch ch--notices-only">{noticeRows}</div>}
      {overlays}
    </>
  }

  if (inPane) {
    return <>
      {paneSlot && createPortal(<>{meta}{actionButtons}</>, paneSlot)}
      {activeNotices.length > 0 && <div className="ch ch--notices-only">{noticeRows}</div>}
      {overlays}
    </>
  }

  return (
    <header className={`ch${stacked ? ' ch--stacked' : ''}`}>
      <h1 className="ch-title" data-titling={writing || undefined}>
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
      {overlays}
    </header>
  )
}

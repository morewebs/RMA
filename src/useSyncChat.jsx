import { useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { X } from '@phosphor-icons/react'
import { signedIn } from './cloud.js'
import { useDialog } from './dialog-focus.js'
import { errorCopy } from './error-copy.js'
import { useConsole } from './state/console.jsx'
import { isNativeChatId } from './state/native-chats.js'
import { descendantsOf } from './team.js'
import { useBack } from './use-back.js'
import './devices.css'
import './panels.css'
import './contextmenu.css'

// The same question from a chat's header and its row, even when the
// conversation isn't on screen. Only confirmation starts the sync.
export function useSyncChat({ onNote } = {}) {
  const [asking, setAsking] = useState(null)
  return {
    menuItem: (chat) => ({ onSelect: () => setAsking(chat) }),
    modal: asking && <SyncChatModal chat={asking} onClose={() => setAsking(null)} onNote={onNote} />,
  }
}

function SyncChatModal({ chat, onClose, onNote }) {
  const { cloud, sessions, syncChat } = useConsole()
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState(null)
  const panelRef = useRef(null)
  const close = () => { if (!busy) onClose() }
  useBack(true, close)
  useDialog(panelRef, close)

  const workers = descendantsOf(sessions, chat.id).some(({ session }) => !session.executor)
  const confirm = async () => {
    if (busy || !signedIn(cloud)) return
    setBusy(true)
    setError(null)
    try {
      await syncChat(chat.id)
      onNote?.('Chat added to Cloud.')
      onClose()
    } catch (err) {
      setError(errorCopy(err))
      setBusy(false)
    }
  }

  return createPortal(
    <div className="dv-modal-backdrop" onMouseDown={(e) => { if (e.target === e.currentTarget) close() }}>
      <div className="dv-modal" ref={panelRef} tabIndex={-1} role="dialog" aria-modal="true" aria-label="Move to Cloud">
        <div className="dv-modal-head">
          <h2 className="dv-modal-title">Move to Cloud?</h2>
          <button type="button" className="dv-modal-close" onClick={close} disabled={busy} title="Close">
            <X size={14} weight="bold" />
          </button>
        </div>
        {chat.localPlan ? (
          <p className="dv-modal-hint">ChatGPT plan chats stay on this computer.</p>
        ) : (
          <>
            <p className="dv-modal-hint">
              Your other devices will get the full history of <strong className="pv">{chat.title}</strong>, including tool output.
              The chat stays in Local and runs on this computer.
            </p>
            {workers && <p className="dv-modal-hint">Worker chats that can sync will move with it.</p>}
            {isNativeChatId(chat.id) && <p className="dv-modal-hint">RMA will first import this chat from its App.</p>}
            {!signedIn(cloud) && <p className="dv-modal-hint" role="status">Sign in to Cloud to continue.</p>}
            {error && <p className="cv-error-line" role="alert">{error}</p>}
          </>
        )}
        <div className="ctx-modal-actions">
          <button type="button" className="pn-btn" onClick={close} disabled={busy}>{chat.localPlan ? 'Close' : 'Cancel'}</button>
          {!chat.localPlan && (
            <button type="button" className="pn-btn" onClick={confirm} disabled={busy || !signedIn(cloud)}>
              {busy ? 'Moving…' : 'Move to Cloud'}
            </button>
          )}
        </div>
      </div>
    </div>,
    document.body,
  )
}

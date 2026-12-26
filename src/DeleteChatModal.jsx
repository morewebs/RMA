import { useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { X } from '@phosphor-icons/react'
import { useBack } from './use-back.js'
import { useDialog } from './dialog-focus.js'
import { harnessName } from './harness-names.js'
import { isActive } from './status-words.js'
import './devices.css'
import './panels.css'
import './contextmenu.css'
import { errorCopy } from './error-copy.js'

// The Apps whose own chats RMA lists beside its own.
const LISTED = ['claude', 'codex']

// Deleting a chat is not undoable, and a synced one goes from every device, so
// it is asked once, in place. Esc / backdrop / X close it like the other
// modals, and Esc here answers only this confirm: a window it was opened over
// stays open behind it. The dialog plumbing (focus in, Tab kept inside, the
// app inert behind, focus back on the opener) is shared; see dialog-focus.js.
export default function DeleteChatModal({ chat, failure = null, onDelete, onClose }) {
  useBack(true, onClose)
  const panelRef = useRef(null)
  useDialog(panelRef, onClose)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState(failure)
  const synced = Boolean(chat.executor)
  const title = chat.title?.trim() || 'This chat'
  const app = harnessName(chat.harness) || 'The App'

  const confirm = async () => {
    setBusy(true)
    setError(null)
    try {
      await onDelete()
      onClose()
    } catch (err) {
      setError(errorCopy(err))
      setBusy(false)
    }
  }

  return createPortal(
    <div
      className="dv-modal-backdrop"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose()
      }}
    >
      <div className="dv-modal" ref={panelRef} tabIndex={-1} role="dialog" aria-modal="true" aria-label="Delete chat">
        <div className="dv-modal-head">
          <h2 className="dv-modal-title">Delete this chat?</h2>
          <button className="dv-modal-close" onClick={onClose} title="Close">
            <X size={14} weight="bold" />
          </button>
        </div>
        {synced ? (
          <p className="dv-modal-hint">
            <strong className="pv">{title}</strong> is deleted here. Any other device it is synced to
            deletes its copy the next time it connects. The files it changed on disk stay where they
            are. This can&apos;t be undone.
          </p>
        ) : (
          <p className="dv-modal-hint">
            RMA&apos;s copy of <strong className="pv">{title}</strong> is deleted from this computer, with
            its messages and pictures. {app}&apos;s own history and your project&apos;s files stay
            {LISTED.includes(chat.harness) ? `, so RMA can still list it as a chat of ${app}.` : '.'} This can&apos;t be undone.
          </p>
        )}
        {isActive(chat.status) && <p className="dv-modal-hint">It is working now, so it is stopped first.</p>}
        {error && <p className="cv-error-line" role="alert">{error}</p>}
        <div className="ctx-modal-actions">
          <button type="button" className="pn-btn" onClick={onClose} disabled={busy}>
            Cancel
          </button>
          <button type="button" className="pn-btn pn-btn--danger" onClick={confirm} disabled={busy}>
            {busy ? 'Deleting...' : synced ? 'Delete everywhere' : 'Delete chat'}
          </button>
        </div>
      </div>
    </div>,
    document.body,
  )
}

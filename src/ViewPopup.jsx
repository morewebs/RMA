import { useLayoutEffect, useRef } from 'react'
import { createPortal } from 'react-dom'
import { CaretLeft, X } from '@phosphor-icons/react'
import { usePhoneLayout } from './phone-layout.js'
import { useBack } from './use-back.js'
import { useDialog } from './dialog-focus.js'
import { OwnHeader } from './phone/PhoneHeader.jsx'
import { attachPage } from './phone/page.js'
import { dismissSurface, followSelection } from './surface-motion.js'
import './view-popup.css'

// One of the app's views (Settings, Metrics, Mobile) in a window of its
// own over the app, so opening it never loses the chat underneath. The
// view keeps its own title; this adds the frame and a way out: the close
// button, Esc, a click outside, or the phone's back gesture. `full` fills the
// app below the title bar instead, for a view with a rail of its own.
export default function ViewPopup({ label, onClose, children, bare = false, full = false }) {
  const phone = usePhoneLayout()
  useBack(true, onClose)
  const panelRef = useRef(null)
  const pageRef = useRef(null)
  const latest = useRef(onClose)
  latest.current = onClose
  useLayoutEffect(() => (phone ? attachPage(pageRef.current, () => latest.current()).detach : undefined), [phone])
  // Esc closes this window unless a layer on top of it takes the key: a
  // dialog the view opened (a delete confirm, the endpoint manager) answers
  // its own Esc and leaves the window behind it open. A view's own use of
  // Esc, a shortcut being recorded, comes first.
  useDialog(panelRef, onClose)
  const dismiss = event => phone ? onClose() : dismissSurface(event, onClose)
  // The phone's page moves aside to reveal the drawer. A fixed dialog
  // inside that transformed page would move and clip with it too.
  const popup = (
    <div
      className={phone ? 'vp-page' : full ? 'vp-backdrop vp-backdrop--full' : 'vp-backdrop'}
      ref={pageRef}
      onMouseDown={phone ? undefined : (e) => {
        if (e.target === e.currentTarget) dismiss(e)
      }}
    >
      <div className={phone ? 'vp-screen' : 'vp-window'} ref={panelRef} tabIndex={-1} role={phone ? 'region' : 'dialog'} aria-modal={phone ? undefined : true} aria-label={label} onClickCapture={followSelection}>
        {!bare && (phone ? (
          <header className="vp-phone-head">
            <button type="button" className="vp-close vp-phone-back" onClick={dismiss} aria-label="Back">
              <CaretLeft size={20} weight="bold" aria-hidden="true" />
            </button>
            <span className="vp-phone-title">{label}</span>
          </header>
        ) : (
          <button type="button" className="vp-close" onClick={dismiss} title="Close" aria-label="Close">
            <X size={14} weight="bold" />
          </button>
        ))}
        <div className="vp-body"><OwnHeader>{children}</OwnHeader></div>
      </div>
    </div>
  )
  return phone ? createPortal(popup, document.body) : popup
}

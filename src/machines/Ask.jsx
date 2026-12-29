// A question about one machine, in the dialog that Delete account asks in: the
// page behind it keeps its place.

import { useRef } from 'react'
import { X } from '@phosphor-icons/react'
import { useDialog } from '../dialog-focus.js'
import { useBack } from '../use-back.js'

export default function Ask({ title, onClose, children }) {
  const panelRef = useRef(null)
  useBack(true, onClose)
  useDialog(panelRef, onClose)
  return (
    <div className="dv-modal-backdrop dv-apps-editor-backdrop" onMouseDown={(event) => { if (event.target === event.currentTarget) onClose() }}>
      <div className="dv-modal dv-apps-editor" data-confirm="" ref={panelRef} tabIndex={-1} role="dialog" aria-modal="true" aria-label={title}>
        <div className="dv-modal-head">
          <h2 className="dv-modal-title">{title}</h2>
          <button type="button" className="dv-modal-close" aria-label="Close" onClick={onClose}><X size={14} /></button>
        </div>
        <div className="mc-ask">{children}</div>
      </div>
    </div>
  )
}

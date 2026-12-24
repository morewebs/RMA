import { useEffect } from 'react'
import './models/model-picker.css'

/// A picker's question about the row just picked, over the menu's lower edge.
/// The press that goes ahead has the focus, so Enter answers it.
export default function PickerAsk({ label, text, confirm, confirmRef, onConfirm, onCancel }) {
  useEffect(() => {
    confirmRef.current?.focus({ preventScroll: true })
  }, [confirmRef, confirm])
  return (
    <div className="mp-ask" role="alertdialog" aria-label={label}>
      <p>{text}</p>
      <div className="mp-ask-actions">
        <button type="button" onClick={onCancel}>Cancel</button>
        <button type="button" ref={confirmRef} className="is-primary" onClick={onConfirm}>{confirm}</button>
      </div>
    </div>
  )
}

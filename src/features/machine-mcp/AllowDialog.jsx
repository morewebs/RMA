import { useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { X } from '@phosphor-icons/react'
import { useBack } from '../../use-back.js'
import { useDialog } from '../../dialog-focus.js'
import '../../devices.css'
import '../../contextmenu.css'
import { problem } from './view.js'

// Asked only while the account is end-to-end encrypted only, because turning
// Machine MCP on then changes a setting for the whole account.
export default function AllowDialog({ onAllow, onClose }) {
  const panelRef = useRef(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState(null)
  const close = () => { if (!busy) onClose() }
  useBack(true, close)
  useDialog(panelRef, close)

  const allow = async () => {
    if (busy) return
    setBusy(true)
    setError(null)
    const failure = await onAllow()
    if (failure) {
      setError(problem(failure))
      setBusy(false)
    } else {
      onClose()
    }
  }

  return createPortal(
    <div className="dv-modal-backdrop" onMouseDown={(event) => { if (event.target === event.currentTarget) close() }}>
      <div className="dv-modal mm-allow" ref={panelRef} tabIndex={-1} role="dialog" aria-modal="true" aria-labelledby="mm-allow-title" aria-describedby="mm-allow-body">
        <div className="dv-modal-head">
          <h2 className="dv-modal-title" id="mm-allow-title">This changes your whole account</h2>
          <button type="button" className="dv-modal-close" onClick={close} aria-label="Close"><X size={14} weight="bold" /></button>
        </div>
        <div className="mm-allow-body" id="mm-allow-body">
          <p>Your account only allows end-to-end encrypted connections, and assistants on the web cannot make those. If you continue, Cloud features turn on:</p>
          <ul>
            <li>What assistants ask for, and what this computer answers, passes through moreweb while it happens. moreweb can read it on the way, and does not store it.</li>
            <li>It applies to your account on every device, not only here. moreweb’s server joins your account as one of its devices, the same as for Cloud MCP.</li>
            <li>Only computers where you turn on Machine MCP can be worked on this way.</li>
          </ul>
          <p>You can go back in Privacy &amp; access on the RMA website. That stops every link.</p>
        </div>
        <p className="mm-note" data-bad="" role="alert">{error}</p>
        <div className="ctx-modal-actions">
          <button type="button" className="pn-btn" onClick={close} disabled={busy}>Cancel</button>
          <button type="button" className="pn-btn mm-primary" onClick={allow} aria-disabled={busy}>{busy ? 'Turning on…' : 'Continue'}</button>
        </div>
      </div>
    </div>,
    document.body,
  )
}

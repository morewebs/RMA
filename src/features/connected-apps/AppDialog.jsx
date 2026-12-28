import { useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { X } from '@phosphor-icons/react'
import Toggle from '../../Toggle.jsx'
import { errorCopy } from '../../error-copy.js'
import { useBack } from '../../use-back.js'
import { useDialog } from '../../dialog-focus.js'
import '../../devices.css'
import '../../panels.css'
import '../../contextmenu.css'
import { choicesOf, connectedApps } from './apps.js'
import './connected-apps.css'

/** What one app may do, one switch for each thing it asked for. */
export default function AppDialog({ row, several, onClose }) {
  const panelRef = useRef(null)
  const [choices, setChoices] = useState(() => choicesOf(row))
  const [busy, setBusy] = useState(null)
  const [error, setError] = useState(null)
  const close = () => { if (!busy) onClose() }
  useBack(true, close)
  useDialog(panelRef, close)

  const { app, source } = row
  const allowed = app.state === 'allowed'
  const granted = choices.filter((choice) => choice.on).map((choice) => choice.id)
  const none = granted.length === 0

  const answer = async (which, work) => {
    if (busy) return
    setBusy(which)
    setError(null)
    try {
      await work()
      onClose()
    } catch (failure) {
      setError(errorCopy(failure))
      setBusy(null)
    }
  }

  return createPortal(
    <div className="dv-modal-backdrop" onMouseDown={(event) => { if (event.target === event.currentTarget) close() }}>
      <div className="dv-modal cna-dialog" ref={panelRef} tabIndex={-1} role="dialog" aria-modal="true" aria-labelledby="cna-title" aria-describedby="cna-lead">
        <div className="dv-modal-head">
          <h2 className="dv-modal-title cna-title" id="cna-title">{allowed ? `What ${app.name} may do` : `Allow ${app.name} to use RMA?`}</h2>
          <button type="button" className="dv-modal-close" onClick={close} aria-label="Close"><X size={14} weight="bold" /></button>
        </div>
        <p className="cna-lead" id="cna-lead">
          An app on {several && source.name ? source.name : 'this computer'} calls itself {app.name}. If you did not connect it, don’t allow it. You can change this later in Settings.
        </p>
        <ul className="cna-choices">
          {choices.map((choice) => (
            <li key={choice.id}>
              <span aria-hidden="true">{choice.label}</span>
              <Toggle
                label={choice.label}
                checked={choice.on}
                pending={busy != null}
                onChange={() => setChoices((all) => all.map((one) => (one.id === choice.id ? { ...one, on: !one.on } : one)))}
              />
            </li>
          ))}
        </ul>
        <p className="cna-note" role="alert">{error}</p>
        <div className="ctx-modal-actions">
          <button type="button" className="pn-btn" aria-disabled={busy != null} onClick={() => answer('refuse', () => connectedApps.refuse(row))}>
            {busy === 'refuse' ? 'Saving…' : 'Don’t allow'}
          </button>
          <button type="button" className="pn-btn cna-primary" disabled={none} aria-disabled={busy != null || none} onClick={() => answer('allow', () => connectedApps.allow(row, granted))}>
            {busy === 'allow' ? 'Saving…' : allowed ? 'Save' : 'Allow'}
          </button>
        </div>
      </div>
    </div>,
    document.body,
  )
}

// A plugin that ships with RMA, in the Installed list: a switch, and no Remove.

import { useRef, useState } from 'react'
import { CaretRight, X } from '@phosphor-icons/react'
import MotionFold from './MotionFold.jsx'
import Toggle from './Toggle.jsx'
import { useDialog } from './dialog-focus.js'
import { errorCopy } from './error-copy.js'
import { builtInEnding, setBuiltIn } from './features/built-in-host.jsx'
import { useBack } from './use-back.js'
import './devices.css'
import './contextmenu.css'

function EndingModal({ ending, onConfirm, onClose }) {
  const panelRef = useRef(null)
  useBack(true, onClose)
  useDialog(panelRef, onClose)
  return (
    <div className="dv-modal-backdrop" onMouseDown={(e) => { if (e.target === e.currentTarget) onClose() }}>
      <div className="dv-modal" ref={panelRef} tabIndex={-1} role="dialog" aria-modal="true" aria-label={ending.title}>
        <div className="dv-modal-head">
          <h2 className="dv-modal-title">{ending.title}</h2>
          <button type="button" className="dv-modal-close" onClick={onClose} title="Close" aria-label="Close">
            <X size={14} weight="bold" />
          </button>
        </div>
        <p className="dv-modal-hint">{ending.body}</p>
        <div className="ctx-modal-actions">
          <button type="button" className="pn-btn" onClick={onClose}>Cancel</button>
          <button type="button" className="pn-btn pn-btn--danger" onClick={onConfirm}>{ending.action}</button>
        </div>
      </div>
    </div>
  )
}

export default function BuiltInPluginRow({ plugin, open, onOpen, onSettings }) {
  const { id, name, description, Icon, enabled, section } = plugin
  const [pending, setPending] = useState(false)
  const [error, setError] = useState(null)
  const [ending, setEnding] = useState(null)

  const run = async (action) => {
    if (pending) return
    setPending(true)
    setError(null)
    try {
      await action()
    } catch (err) {
      setError(`Could not turn ${enabled ? 'off' : 'on'} ${name}. ${errorCopy(err)}`)
    } finally {
      setPending(false)
    }
  }
  const toggle = () => run(async () => {
    const ends = enabled ? await builtInEnding(id) : null
    if (ends) setEnding(ends)
    else await setBuiltIn(id, !enabled)
  })

  return (
    <div className="pg-installed-item">
      <div className="pg-installed-line">
        <button className="pg-main pg-installed-summary" type="button" aria-expanded={open} onClick={onOpen}>
          <span className="pg-icon-tile" style={{ width: 36, height: 36 }} aria-hidden="true"><Icon size={24} /></span>
          <span className="pg-installed-copy">
            <span className="pn-name">{name}<span className="pg-badge-harness">Built in</span></span>
            <span className="pn-detail">{description}</span>
          </span>
          <CaretRight size={14} aria-hidden="true" />
        </button>
        <div className="pn-actions">
          <Toggle variant="inline" checked={enabled} label={`Enable ${name} (built in)`} pending={pending} onChange={toggle} />
        </div>
      </div>
      {error && <p className="pn-error pg-switch-error" role="alert">{error}</p>}
      <MotionFold open={open}>{open && (
        <div className="pg-installed-detail">
          <div>Comes with RMA and updates with it. It can be turned off, not removed.</div>
          <p>Turning off a plugin keeps its settings.</p>
          {enabled && section && (
            <div className="pg-installed-controls">
              <button type="button" className="pn-btn" onClick={() => onSettings(section)}>Settings</button>
            </div>
          )}
        </div>
      )}</MotionFold>
      {ending && (
        <EndingModal
          ending={ending}
          onClose={() => setEnding(null)}
          onConfirm={() => { setEnding(null); run(() => setBuiltIn(id, false)) }}
        />
      )}
    </div>
  )
}

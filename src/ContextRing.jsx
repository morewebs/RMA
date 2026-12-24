// How full the conversation is, in the App's own numbers. The ring fills only
// against a limit the App reported. Without one there is no fraction to draw,
// so the count stands alone, and before the first report the ring is empty.

import { useEffect, useId, useRef, useState } from 'react'
import { useEscLayer } from './esc-layer.js'
import './contextring.css'

function formatTokens(n) {
  if (n >= 1_000_000) {
    const m = n / 1_000_000
    return Number.isInteger(m) ? `${m}M` : `${m.toFixed(1)}M`
  }
  if (n >= 1000) return `${Math.round(n / 1000)}k`
  return String(Math.max(0, Math.round(n)))
}

function Row({ name, value }) {
  return (
    <div className="nc-ctx-row">
      <span>{name}</span>
      <span>{value}</span>
    </div>
  )
}

// `added`: about how many of the used tokens RMA itself put there, or null
// when the daemon does not say.
export default function ContextRing({ used = null, window = null, added = null }) {
  const [open, setOpen] = useState(false)
  const root = useRef(null)
  const cardId = useId()
  useEscLayer(open, () => setOpen(false))
  // A press or a focus anywhere else puts the card away.
  useEffect(() => {
    if (!open) return undefined
    const away = (event) => { if (!root.current?.contains(event.target)) setOpen(false) }
    document.addEventListener('pointerdown', away)
    document.addEventListener('focusin', away)
    return () => {
      document.removeEventListener('pointerdown', away)
      document.removeEventListener('focusin', away)
    }
  }, [open])
  const known = Number.isFinite(used)
  const limit = window > 0 ? window : null
  const frac = known && limit ? Math.min(1, Math.max(0, used / limit)) : 0
  const pct = Math.round(frac * 100)
  const circumference = 2 * Math.PI * 6
  const level = frac >= 0.95 ? 'full' : frac >= 0.8 ? 'high' : undefined
  const label = !known ? 'Context: not reported yet'
    : limit ? `Context: ${formatTokens(used)} of ${formatTokens(limit)} tokens, ${pct}%`
      : `Context: ${formatTokens(used)} tokens`
  return (
    <div className="nc-ring-wrap" data-level={level} data-open={open || undefined} ref={root}>
      <button type="button" className="nc-ring-button" aria-label={label} aria-expanded={open} aria-controls={cardId} onClick={() => setOpen(!open)}>
        {known && !limit ? <span className="nc-ring-count">{formatTokens(used)} tokens</span> : <>
          <svg className="nc-ring" viewBox="0 0 16 16" width="16" height="16" aria-hidden="true">
            <circle className="nc-ring-track" cx="8" cy="8" r="6" />
            {frac > 0 && (
              <circle
                className="nc-ring-fill"
                cx="8"
                cy="8"
                r="6"
                strokeDasharray={circumference}
                strokeDashoffset={circumference * (1 - frac)}
              />
            )}
          </svg>
          {/* The number is what tells a meter from a spinner. */}
          {known && <span className="nc-ring-count">{pct}%</span>}
        </>}
      </button>
      <div className="nc-ctx-card" id={cardId} role="group" aria-label="Context">
        <div className="nc-ctx-title">Context</div>
        {known ? (
          <div className="nc-ctx-num">
            {formatTokens(used)} <span>{limit ? `/ ${formatTokens(limit)} ` : ''}tokens</span>
          </div>
        ) : <Row name="Used" value="not reported yet" />}
        {known && limit && <>
          <div className="nc-ctx-bar">
            <span style={{ width: `${pct}%` }} />
          </div>
          <Row name="Used" value={`${pct}%`} />
          <Row name="Remaining" value={formatTokens(Math.max(0, limit - used))} />
        </>}
        {known && !limit && <Row name="Limit" value="not reported" />}
        {added != null && <Row name="Added by RMA" value={`~${formatTokens(added)}`} />}
      </div>
    </div>
  )
}

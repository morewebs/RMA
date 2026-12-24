// How full the conversation is, in the App's own numbers. The ring fills only
// against a limit the App reported. Without one there is no fraction to draw,
// so the count stands alone, and before the first report the ring is empty.
//
// Its card answers three things in order: how much room is left, what fills
// the rest, and how to get room back.

import { useEffect, useId, useRef, useState } from 'react'
import { addedTokens } from './added-context.js'
import { useEscLayer } from './esc-layer.js'
import './contextring.css'

// How many of RMA's own parts are named before the rest become one row.
const NAMED_PARTS = 3

function formatTokens(n) {
  if (n >= 999_500) return `${Number((n / 1_000_000).toFixed(1))}M`
  if (n >= 9_950) return `${Math.round(n / 1000)}k`
  if (n >= 1000) return `${Number((n / 1000).toFixed(1))}k`
  return String(Math.max(0, Math.round(n)))
}

function topParts(rows) {
  if (rows.length <= NAMED_PARTS + 1) return rows
  const rest = rows.slice(NAMED_PARTS).reduce((sum, [, tokens]) => sum + tokens, 0)
  return [...rows.slice(0, NAMED_PARTS), ['everything else', rest]]
}

function Row({ name, tokens, kind }) {
  return (
    <div className="nc-ctx-row" data-kind={kind}>
      <dt>{name}</dt>
      <dd>~{formatTokens(tokens)}</dd>
    </div>
  )
}

// `added`: what RMA itself put there, as [name, tokens] rows, or null when
// the daemon does not say. `summarized`: the App just summarized the chat and
// has not reported a size since. `onSummarize` is null for an App that cannot
// be asked to; `wait` says why it cannot be asked right now.
export default function ContextRing({ used = null, window = null, added = null, app = null, summarized = false, onSummarize = null, wait = null }) {
  const [open, setOpen] = useState(false)
  const root = useRef(null)
  const trigger = useRef(null)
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
  const name = app ?? 'The App'
  const left = known && limit ? Math.max(0, limit - used) : null
  // RMA's share is an estimate, so it can never claim more than was reported.
  const ours = known ? Math.min(used, addedTokens(added) ?? 0) : 0
  const [headline, detail] = summarized && !known
    ? ['Chat summarized', 'The new size shows after the next reply.']
    : !known ? ['Not measured yet', `${name} reports it with a reply.`]
      : !limit ? [`${formatTokens(used)} tokens used`, `${name} has not said how much fits.`]
        : [left > 0 ? `${formatTokens(left)} tokens left` : 'No room left', `${formatTokens(used)} of ${formatTokens(limit)} used`]
  const summarize = () => {
    setOpen(false)
    trigger.current?.focus()
    onSummarize()
  }
  return (
    <div className="nc-ring-wrap" data-level={level} data-open={open || undefined} ref={root}>
      <button type="button" className="nc-ring-button" ref={trigger} aria-label={label} aria-expanded={open} aria-controls={cardId} onClick={() => setOpen(!open)}>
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
        <p className="nc-ctx-left">{headline}</p>
        <p className="nc-ctx-detail">{detail}</p>
        {limit && known && (
          <div className="nc-ctx-bar" aria-hidden="true">
            {used > ours && <span data-kind="chat" style={{ width: `${frac * (1 - ours / used) * 100}%` }} />}
            {ours > 0 && <span data-kind="rma" style={{ width: `${frac * (ours / used) * 100}%` }} />}
          </div>
        )}
        {ours > 0 && (
          <dl className="nc-ctx-parts">
            <Row name={app ? `Chat and ${app}` : 'Chat and App'} tokens={used - ours} kind="chat" />
            <Row name="Added by RMA" tokens={ours} kind="rma" />
            {added.length > 1 && topParts(added).map(([part, tokens]) => <Row key={part} name={part} tokens={tokens} />)}
          </dl>
        )}
        {onSummarize && known && (
          <div className="nc-ctx-act">
            <p id={`${cardId}-act`}>{wait ?? 'Frees up room. Your messages stay visible.'}</p>
            <button type="button" className="nc-ctx-summarize" disabled={Boolean(wait)} aria-describedby={`${cardId}-act`} onClick={summarize}>Summarize</button>
          </div>
        )}
      </div>
    </div>
  )
}

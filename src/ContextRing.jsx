// The context ring under the message box, with its card. A phone has the same
// card as a sheet (ContextSheet.jsx).

import { useEffect, useId, useRef, useState } from 'react'
import { ContextCard, ContextMeter, readContext } from './context-card.jsx'
import { useEscLayer } from './esc-layer.js'

export default function ContextRing(props) {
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
  const facts = readContext(props)
  const summarize = props.onSummarize && (() => {
    setOpen(false)
    trigger.current?.focus()
    props.onSummarize()
  })
  return (
    <div className="nc-ring-wrap" data-level={facts.level} data-open={open || undefined} ref={root}>
      <button type="button" className="nc-ring-button" ref={trigger} aria-label={facts.label} aria-expanded={open} aria-controls={cardId} onClick={() => setOpen(!open)}>
        <ContextMeter facts={facts} />
      </button>
      <div className="nc-ctx-card" id={cardId} role="group" aria-label="Context">
        <ContextCard {...props} facts={facts} onSummarize={summarize} />
      </div>
    </div>
  )
}

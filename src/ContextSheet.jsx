// The context card on a phone: a sheet, opened from the chat's menu.

import { useRef } from 'react'
import { createPortal } from 'react-dom'
import { ContextCard, readContext } from './context-card.jsx'
import { useDialog } from './dialog-focus.js'
import { usePhoneSheet } from './phone/sheet.js'
import { useBack } from './use-back.js'

export default function ContextSheet({ onClose, ...props }) {
  const panelRef = useRef(null)
  const facts = readContext(props)
  useBack(true, onClose)
  usePhoneSheet(panelRef, onClose, true)
  useDialog(panelRef, onClose)
  const summarize = props.onSummarize && (() => {
    onClose()
    props.onSummarize()
  })
  return createPortal((
    <div className="nc-ctx-card" data-level={facts.level} role="dialog" aria-modal="true" aria-label="Context" tabIndex={-1} ref={panelRef}>
      <ContextCard {...props} facts={facts} onSummarize={summarize} />
    </div>
  ), document.body)
}

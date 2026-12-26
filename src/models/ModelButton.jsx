// The model and its effort, as one control of the message box. It opens the
// model menu (ModelPicker.jsx), where both can be changed.

import { Lightning } from '@phosphor-icons/react'
import { modelButtonName } from './model-button.js'
import './model-controls.css'

/// `tiers` are the efforts the model offers and `effort` the one chosen. A
/// model without any shows only its name.
export default function ModelButton({ model, tiers = [], effort = null, fast = false, unset = false, open, disabled, title, onClick }) {
  const shown = tiers.length && effort ? effort : null
  return (
    <button
      type="button"
      className="nc-meta nc-meta--picker"
      onClick={onClick}
      disabled={disabled}
      aria-haspopup="dialog"
      aria-expanded={open}
      aria-label={modelButtonName({ model, tiers, effort, fast })}
      data-picker="model"
      data-unset={unset || undefined}
      title={title}
    >
      <span className="nc-picker-value">
        <span className="nc-control-label">{model}</span>
        {fast && <Lightning size={12} weight="fill" className="nc-model-fast" aria-hidden="true" />}
        {shown && <span className="nc-model-effort">{shown}</span>}
      </span>
    </button>
  )
}

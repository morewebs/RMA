// The pieces Settings pages are built from: a titled card of rows, a row that
// folds rarely used rows away, and a control for picking one of a few.

import { useId } from 'react'
import { CaretRight } from '@phosphor-icons/react'
import './settings-controls.css'

export function SettingsGroup({ title, note, children, ...rest }) {
  return (
    <div className="stg-group" {...rest}>
      {title && <h3 className="stg-list-heading">{title}</h3>}
      {note && <p className="stg-group-note">{note}</p>}
      <div className="pn-list pn-list--tight">{children}</div>
    </div>
  )
}

// A row that opens to more rows. The rows stay in the document while it is
// closed, so a search result or a link can find one and open the way to it.
export function SettingsFold({ title, detail, children, ...rest }) {
  return (
    <details className="stg-fold" {...rest}>
      <summary className="stg-fold-head">
        <span className="stg-fold-words">
          <span className="pn-name">{title}</span>
          {detail && <span className="pn-detail">{detail}</span>}
        </span>
        <CaretRight size={14} className="stg-fold-caret" aria-hidden="true" />
      </summary>
      <div className="stg-fold-body">{children}</div>
    </details>
  )
}

/** Opens every fold `element` sits in, so it can be shown and focused. */
export function openFolds(element) {
  for (let fold = element?.closest('details'); fold; fold = fold.parentElement?.closest('details')) fold.open = true
}

/** One of a few short choices, all in view. `options` are `{ id, name }`. */
export function Segmented({ label, value, options, onChange, disabled = false }) {
  const group = useId()
  return (
    <div className="stg-seg" role="radiogroup" aria-label={label}>
      {options.map((option) => (
        <label key={option.id} className="stg-seg-option">
          <input type="radio" name={group} checked={option.id === value} disabled={disabled}
            onChange={() => onChange(option.id)} />
          <span>{option.name}</span>
        </label>
      ))}
    </div>
  )
}

import { X } from '@phosphor-icons/react'
import './search-reset.css'

export default function SearchResetButton({ variant, label = 'Clear search', onClear, inputRef }) {
  return (
    <button
      type="button"
      className="search-reset"
      data-variant={variant}
      title={label}
      aria-label={label}
      onClick={() => {
        onClear()
        inputRef?.current?.focus({ preventScroll: true })
      }}
    >
      <X size={12} weight="bold" aria-hidden="true" />
    </button>
  )
}

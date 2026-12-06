import './toggle.css'

// A pending write must not steal focus or change the last confirmed state.
export default function Toggle({ checked, onChange, label, disabled = false, pending = false, title, variant }) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      aria-disabled={pending || undefined}
      title={title}
      disabled={disabled}
      data-variant={variant}
      className={checked ? 'tg-switch on' : 'tg-switch'}
      onClick={pending ? undefined : onChange}
    >
      <span className="tg-knob" aria-hidden="true" />
    </button>
  )
}

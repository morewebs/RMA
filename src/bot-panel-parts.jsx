// What the deeper screens of a bot's panel are made of: a labelled field, a
// field that opens a list, a part kept folded, and the row that saves.

import { useState } from 'react'
import { CaretDown, CaretRight } from '@phosphor-icons/react'
import PickerMenu from './PickerMenu.jsx'
import { errorCopy } from './error-copy.js'

/// A button that waits, or goes away once it has done its work, drops the
/// keyboard. It stays on that button, or on the screen it was on.
function keepFocus() {
  const at = document.activeElement
  const screen = at?.closest?.('.bp-panel-body, [role="dialog"]')
  return () => setTimeout(() => {
    if (!screen?.isConnected || document.activeElement !== document.body) return
    ;(at.isConnected && !at.disabled ? at : screen).focus({ preventScroll: true })
  })
}

/// One save at a time, and what went wrong with the last one.
export function useSaving() {
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState(null)
  const run = async (work) => {
    const refocus = keepFocus()
    setBusy(true)
    setError(null)
    try {
      await work()
      return true
    } catch (err) {
      setError(errorCopy(err))
      return false
    } finally {
      setBusy(false)
      refocus()
    }
  }
  return { busy, error, setError, run }
}

export function PanelField({ label, note = null, error = null, children }) {
  return (
    <label className="bp-form-field">
      <span>{label}</span>
      {children}
      {error ? <small className="is-error" role="alert">{error}</small> : note && <small>{note}</small>}
    </label>
  )
}

/// A field whose value is picked from a list.
export function PanelPick({ label, value, items, onChange, picker, icon = null, renderIcon = null, note = null, disabled = false, hidden = false }) {
  const [opener, setOpener] = useState(null)
  const chosen = items.find((item) => item.id === value)
  return (
    <div className="bp-form-field">
      <span className={hidden ? 'bp-sr' : undefined}>{label}</span>
      <button type="button" className="bp-pick" data-picker={picker} disabled={disabled} aria-haspopup="listbox" aria-expanded={Boolean(opener)}
        aria-label={`${label}: ${chosen?.name ?? ''}`} onClick={(event) => setOpener(opener ? null : event.currentTarget)}>
        {icon}
        <span className="bp-pick-label pv">{chosen?.name ?? 'Choose'}</span>
        <CaretDown size={12} aria-hidden="true" />
      </button>
      {note && <small>{note}</small>}
      {opener && (
        <PickerMenu label={label} portal opener={opener} hideSearch={items.length < 9} wide={items.some((item) => item.detail)} items={items} selectedId={value}
          renderIcon={renderIcon} onChoose={(id) => { setOpener(null); onChange(id) }} onClose={() => setOpener(null)} />
      )}
    </div>
  )
}

export function PanelFold({ label, children, open = false }) {
  return (
    <details className="bp-fold" open={open || undefined}>
      <summary><CaretRight size={12} aria-hidden="true" />{label}</summary>
      <div>{children}</div>
    </details>
  )
}

/// A row that leads one step further in.
export function PanelRow({ icon: Icon = null, label, detail = null, step = undefined, onClick }) {
  return (
    <button type="button" className="bp-step" data-step={step} onClick={onClick}>
      {Icon && <Icon size={16} aria-hidden="true" />}
      <span><b>{label}</b>{detail && <small className="pv">{detail}</small>}</span>
      <CaretRight size={12} aria-hidden="true" />
    </button>
  )
}

export function PanelFoot({ saving, changed = true, onCancel, onSave, label = 'Save' }) {
  return (
    <div className="bp-form-foot">
      <span role={saving.error ? 'alert' : undefined}>{saving.error}</span>
      <button type="button" className="bt-btn bt-btn--sm" disabled={saving.busy} onClick={onCancel}>Cancel</button>
      <button type={onSave ? 'button' : 'submit'} className="bt-btn bt-btn--sm bt-btn--primary" disabled={!changed || saving.busy} onClick={onSave}>
        {saving.busy ? 'Saving…' : label}
      </button>
    </div>
  )
}

/// Enter in a field saves, as Save does.
export const submitted = (save) => (event) => {
  event.preventDefault()
  void save()
}

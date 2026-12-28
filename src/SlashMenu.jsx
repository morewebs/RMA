// The / menu over a message box. The message keeps the keyboard: this only
// draws the rows useComposerMenus.jsx holds, and reports what was pressed.

import { Fragment, useEffect, useLayoutEffect, useRef } from 'react'
import { createPortal } from 'react-dom'
import {
  ArrowUUpLeft, At, Copy, Export, Gauge, Lightning, NotePencil, Paperclip, Robot, ShieldCheck,
} from '@phosphor-icons/react'
import { EffortTrack } from './EffortPicker.jsx'
import { SlashKey } from './SlashKey.jsx'
import { useDialog } from './dialog-focus.js'
import { effortLabel } from './effort-picker.js'
import { usePhoneSheet } from './phone/sheet.js'
import { roomAbove } from './room-above.js'
import { boldRange } from './slash-menu.js'
import { useBack } from './use-back.js'
import './effort-panel.css'
import './slash-menu.css'

const ICONS = {
  attach: Paperclip,
  mention: At,
  revert: ArrowUUpLeft,
  copy: Copy,
  export: Export,
  new: NotePencil,
  model: Robot,
  effort: Gauge,
  fast: Lightning,
  permission: ShieldCheck,
}

function CommandName({ label, query }) {
  const bold = boldRange(label, query)
  if (!bold) return <span className="sm-name">{label}</span>
  return (
    <span className="sm-name">
      {label.slice(0, bold.start)}
      <b>{label.slice(bold.start, bold.end)}</b>
      {label.slice(bold.end)}
    </span>
  )
}

function rowState(row) {
  if (row.kind === 'switch') return row.on ? 'On' : 'Off'
  if (row.kind === 'slider') return row.value ? effortLabel(row.value) : 'App default'
  return row.value ?? null
}

function Row({ id, row, query, active, onPick, onPoint, onEffort }) {
  const ref = useRef(null)
  useEffect(() => {
    if (active) ref.current?.scrollIntoView({ block: 'nearest' })
  }, [active])
  const command = row.kind === 'command'
  const Icon = ICONS[row.id]
  const state = command ? null : rowState(row)
  return (
    <div id={id} ref={ref} role="option" className="sm-row" data-kind={row.kind} data-active={active || undefined}
      aria-selected={active} aria-disabled={row.disabled || undefined}
      aria-checked={row.kind === 'switch' ? row.on : undefined}
      aria-label={command ? undefined : [row.label, state].filter(Boolean).join(', ')}
      onMouseMove={() => { if (!active && !row.disabled) onPoint() }}
      onClick={() => { if (!row.disabled && row.kind !== 'slider') onPick() }}>
      {Icon && <Icon className="sm-icon" size={16} aria-hidden="true" />}
      {command ? <CommandName label={row.label} query={query} /> : <span className="sm-label">{row.label}</span>}
      {row.also && <span className="sm-also">{row.also}</span>}
      {command && row.hint && !row.disabled && <span className="sm-also">{row.hint}</span>}
      {command && <span className="sm-detail">{row.disabled ? row.why : row.detail}</span>}
      {row.origin && <span className="sm-origin">{row.origin}</span>}
      {row.kind === 'slider' && <div className="sm-slider"><EffortTrack quiet tiers={row.tiers} value={row.value} onEffort={onEffort} /></div>}
      {state && <span className="sm-state">{state}</span>}
      {row.kind === 'switch' && <span className="sm-switch" data-on={row.on || undefined} aria-hidden="true" />}
    </div>
  )
}

export default function SlashMenu({ id, rows, active, query, onPick, onPoint, onEffort }) {
  const ref = useRef(null)
  useLayoutEffect(() => roomAbove(ref.current), [])
  // A new word starts at the top of its list.
  useLayoutEffect(() => {
    if (ref.current) ref.current.scrollTop = 0
  }, [query])
  return (
    <div className="sm" id={id} ref={ref} role="listbox" aria-label={query ? 'Slash commands' : 'What this chat can do'}
      // A press on the menu leaves the keyboard with the message.
      onMouseDown={(event) => event.preventDefault()}>
      {rows.map((row, index) => row.note ? <p key={row.key} className="sm-note">{row.detail}</p> : (
        <Fragment key={row.key}>
          {row.group !== rows[index - 1]?.group && <div className="sm-group" role="presentation">{row.group}</div>}
          <Row id={`${id}-${index}`} row={row} query={query} active={index === active}
            onPick={() => onPick(row)} onPoint={() => onPoint(index)} onEffort={(tier) => onEffort(row, tier)} />
        </Fragment>
      ))}
    </div>
  )
}

/// The same rows as a phone's sheet, for the / button. Nothing is written in
/// the message until a command is picked.
export function SlashSheet({ rows, onPick, onEffort, onClose }) {
  const panelRef = useRef(null)
  useBack(true, onClose)
  usePhoneSheet(panelRef, onClose, true)
  useDialog(panelRef, onClose)
  return createPortal((
    <div className="sm-sheet" ref={panelRef} role="dialog" aria-modal="true" aria-label="Commands" tabIndex={-1}>
      {rows.map((row, index) => row.note ? <p key={row.key} className="sm-note">{row.detail}</p> : (
        <Fragment key={row.key}>
          {row.group !== rows[index - 1]?.group && <div className="sm-group" role="presentation">{row.group}</div>}
          <SheetRow row={row} onPick={() => onPick(row)} onEffort={(tier) => onEffort(row, tier)} />
        </Fragment>
      ))}
    </div>
  ), document.body)
}

function SheetRow({ row, onPick, onEffort }) {
  const Icon = ICONS[row.id]
  const command = row.kind === 'command'
  const state = command ? null : rowState(row)
  const words = <>
    {Icon && <Icon className="sm-icon" size={22} aria-hidden="true" />}
    <span className="sm-words">
      <span>{row.label}{command && row.hint && !row.disabled && <span className="sm-also"> {row.hint}</span>}</span>
      {command && <span className="sm-detail">{row.disabled ? row.why : row.detail}</span>}
    </span>
    {row.origin && <span className="sm-origin">{row.origin}</span>}
    {state && row.kind !== 'switch' && <span className="sm-state">{state}</span>}
    {row.kind === 'switch' && <span className="sm-switch" data-on={row.on || undefined} aria-hidden="true" />}
  </>
  if (row.kind === 'slider') {
    return (
      <div className="sm-sheet-effort">
        <div className="sm-sheet-row">{words}</div>
        <EffortTrack quiet tiers={row.tiers} value={row.value} onEffort={onEffort} />
      </div>
    )
  }
  return (
    <button type="button" className="sm-sheet-row" disabled={row.disabled} onClick={onPick}
      role={row.kind === 'switch' ? 'switch' : undefined} aria-checked={row.kind === 'switch' ? Boolean(row.on) : undefined}>
      {words}
    </button>
  )
}

/// The start of a message box's controls: its + and, beside it, the / that
/// opens the same panel for a finger or a mouse.
export function ComposerStart({ menus, disabled = false, children }) {
  return (
    <div className="ca-start">
      {children}
      <button type="button" className="nc-meta ca-attach ca-slash" data-picker="slash" disabled={disabled}
        aria-label="Commands" title="Commands" aria-haspopup="listbox" aria-expanded={menus.slashOpen}
        onMouseDown={(event) => event.preventDefault()} onClick={menus.toggleSlash}>
        <SlashKey size={21} />
      </button>
    </div>
  )
}

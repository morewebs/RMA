import { useEffect, useRef, useState } from 'react'
import { t } from '../../i18n/index.js'
import { useEscLayer } from '../../esc-layer.js'
import { ISLAND_PALETTE } from './colours.js'

/** A colour dot that opens the island's palette. */
export default function Swatch({ name, colour, changed, disabled, onChoose }) {
  const [open, setOpen] = useState(false)
  const box = useRef(null)
  const dot = useRef(null)
  const close = () => {
    setOpen(false)
    dot.current?.focus()
  }
  useEscLayer(open, close)
  useEffect(() => {
    if (!open) return undefined
    box.current?.querySelector('[aria-selected="true"], [role="option"]')?.focus()
    const outside = (event) => { if (!box.current?.contains(event.target)) setOpen(false) }
    window.addEventListener('pointerdown', outside)
    return () => window.removeEventListener('pointerdown', outside)
  }, [open])
  const move = (event) => {
    const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[event.key]
    if (!step) return
    event.preventDefault()
    const all = [...box.current.querySelectorAll('button')]
    all[(all.indexOf(document.activeElement) + step + all.length) % all.length]?.focus()
  }
  const choose = (value) => {
    onChoose(value)
    close()
  }
  const label = t('Colour of {name}', { name })
  return (
    <span className="isl-swatch" ref={box}>
      <button ref={dot} type="button" className="isl-swatch-dot" style={{ '--swatch': colour }} disabled={disabled}
        aria-label={label} title={label} aria-haspopup="listbox" aria-expanded={open} onClick={() => setOpen(!open)} />
      {open && (
        <span className="isl-palette" role="listbox" aria-label={label} onKeyDown={move}>
          {ISLAND_PALETTE.map((value) => (
            <button key={value} type="button" role="option" aria-selected={value === colour} aria-label={value}
              className="isl-swatch-dot" style={{ '--swatch': value }} onClick={() => choose(value)} />
          ))}
          {changed && (
            <button type="button" role="option" aria-selected={false} className="isl-palette-default"
              onClick={() => choose(null)}>{t('Default')}</button>
          )}
        </span>
      )}
    </span>
  )
}

// The keys that a phone's keyboard does not have, in one row on top of it.

import { useEffect, useRef } from 'react'
import { ArrowDown, ArrowLeft, ArrowRight, ArrowUp } from '@phosphor-icons/react'
import { haptic } from '../../haptics.js'

const WAIT_MS = 380
const AGAIN_MS = 60
const ARROWS = [['ArrowUp', 'Up', ArrowUp], ['ArrowDown', 'Down', ArrowDown], ['ArrowLeft', 'Left', ArrowLeft], ['ArrowRight', 'Right', ArrowRight]]

/** Pressed without taking the keyboard away from the terminal. An arrow repeats while it is held. */
function Key({ label, onPress, repeats = false, children, ...button }) {
  const timer = useRef(null)
  const latest = useRef(onPress)
  latest.current = onPress
  const stop = () => { clearTimeout(timer.current); timer.current = null }
  useEffect(() => stop, [])
  const again = (wait) => { timer.current = setTimeout(() => { latest.current(); again(AGAIN_MS) }, wait) }
  return (
    <button type="button" className="tm-key" aria-label={label} tabIndex={-1} {...button}
      onPointerDown={(event) => {
        event.preventDefault()
        if (!repeats) return
        haptic('tick')
        latest.current()
        again(WAIT_MS)
      }}
      onPointerUp={stop} onPointerCancel={stop} onPointerLeave={stop}
      onMouseDown={(event) => event.preventDefault()}
      onClick={(event) => {
        // A screen reader presses without a pointer.
        if (repeats && event.detail) return
        haptic('tick')
        latest.current()
      }}>{children}</button>
  )
}

/** `copied` says so for a moment, where Copy was pressed. */
export default function Keys({ onKey, onPaste, ctrl, onCtrl, picked, copied, onCopy, onDone }) {
  if (picked) {
    return (
      <div className="tm-keys" role="toolbar" aria-label="Selected text">
        <span className="tm-keys-says">Drag to select more</span>
        <Key label="Cancel" onPress={onDone}>Cancel</Key>
        <Key label="Copy" data-main="" onPress={onCopy}>Copy</Key>
      </div>
    )
  }
  return (
    <div className="tm-keys" role="toolbar" aria-label="More keys">
      <Key label="Escape" onPress={() => onKey('Escape')}>Esc</Key>
      <Key label="Tab" onPress={() => onKey('Tab')}>Tab</Key>
      <Key label="Control" aria-pressed={ctrl} onPress={onCtrl}>Ctrl</Key>
      {ARROWS.map(([key, name, Icon]) => <Key key={key} label={name} repeats onPress={() => onKey(key)}><Icon size={18} aria-hidden="true" /></Key>)}
      <Key label="Paste" onPress={onPaste}>{copied ? 'Copied' : 'Paste'}</Key>
      <span className="tm-heard" role="status">{copied ? 'Copied' : ''}</span>
    </div>
  )
}

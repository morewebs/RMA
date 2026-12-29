// Where a phone's keyboard types. Its suggestions and its swiping replace whole
// words, which the field of xterm.js cannot follow, so this one tells what
// changed. Nothing is ever kept in it.

import { useImperativeHandle, useRef } from 'react'
import { keyWord, typedBetween } from './keys.js'

// Something to delete: a keyboard says nothing about Backspace in an empty field.
const PAD = '  '

/** `ref` has `focus()`, `blur()` and `focused()`. `onText` gets what was typed, and whether it is one letter. */
export default function Typist({ ref, onText, onFocus, modes }) {
  const field = useRef(null)
  const before = useRef(PAD)
  const reset = () => {
    const at = field.current
    at.value = PAD
    before.current = PAD
    at.setSelectionRange(PAD.length, PAD.length)
  }
  useImperativeHandle(ref, () => ({
    focus: () => { field.current.focus({ preventScroll: true }); reset() },
    blur: () => field.current.blur(),
    focused: () => document.activeElement === field.current,
  }), [])
  return (
    <textarea ref={field} className="tm-field" defaultValue={PAD} aria-label="Type in the terminal" rows={1}
      autoCapitalize="none" autoCorrect="off" autoComplete="off" spellCheck={false} enterKeyHint="send" inputMode="text"
      onFocus={() => { reset(); onFocus?.(true) }} onBlur={() => onFocus?.(false)}
      onInput={(event) => {
        const now = event.currentTarget.value
        const typed = typedBetween(before.current, now)
        before.current = now
        if (typed) onText(typed)
        if (!event.nativeEvent.isComposing) reset()
      }}
      onCompositionEnd={() => requestAnimationFrame(() => { if (field.current) reset() })}
      onPaste={(event) => {
        event.preventDefault()
        onText(event.clipboardData.getData('text/plain'), true)
      }}
      onKeyDown={(event) => {
        // A keyboard that is really there: the keys that change no text.
        if (event.nativeEvent.isComposing || event.metaKey || event.key === 'Enter' || event.key === 'Backspace') return
        const plain = event.key.length === 1
        if (plain && !event.ctrlKey) return
        const word = keyWord(event.key, { ctrl: event.ctrlKey, shift: event.shiftKey, app: modes().applicationCursorKeysMode })
        if (!word) return
        event.preventDefault()
        onText(word)
      }} />
  )
}

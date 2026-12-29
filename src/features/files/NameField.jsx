// A name being typed, in the row it will have.

import { useEffect, useRef, useState } from 'react'
import { nameProblem, stemLength } from './paths.js'

export default function NameField({ folder, isFolder, value, label, busy = false, error = null, onDone, onCancel }) {
  const [name, setName] = useState(value)
  const [tried, setTried] = useState(false)
  const field = useRef(null)
  const over = useRef(false)
  useEffect(() => {
    field.current?.focus({ preventScroll: true })
    field.current?.setSelectionRange(0, stemLength(value, isFolder))
  }, [value, isFolder])
  useEffect(() => { if (error) { over.current = false; field.current?.focus({ preventScroll: true }) } }, [error])
  const problem = (tried && nameProblem(name, folder)) || error
  const done = () => {
    if (over.current) return
    if (!name.trim() || name === value) { over.current = true; onCancel(); return }
    setTried(true)
    if (nameProblem(name, folder)) return
    over.current = true
    onDone(name)
  }
  return (
    <span className="fm-naming" onClick={(event) => event.stopPropagation()} onPointerDown={(event) => event.stopPropagation()}>
      <input ref={field} value={name} aria-label={label} aria-invalid={problem ? 'true' : undefined} readOnly={busy} spellCheck={false} autoCapitalize="none" autoComplete="off" maxLength={255}
        onChange={(event) => setName(event.target.value)} onBlur={done}
        onKeyDown={(event) => {
          event.stopPropagation()
          if (event.key === 'Enter' && !event.nativeEvent.isComposing) { event.preventDefault(); done() }
          if (event.key === 'Escape') { event.preventDefault(); over.current = true; onCancel() }
        }} />
      {problem && <span className="fm-naming-problem" role="alert">{problem}</span>}
    </span>
  )
}

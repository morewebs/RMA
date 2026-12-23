import { useEffect, useId, useRef, useState } from 'react'
import { cleanName, renameState } from './rename-chat.js'
import { errorCopy } from './error-copy.js'
import './chat-title.css'

/// A chat's name, edited where it is read: a click turns it into a field of
/// the same size, Enter or leaving it saves, Esc puts the old name back. An
/// emptied field is a change of mind, not a name. A name the daemon refuses
/// stays in the field with the reason under it.
export default function ChatTitle({ title, onRename = null, privacy = false, className = '' }) {
  const [draft, setDraft] = useState(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState(null)
  // The saved name shows until the console's own record carries it.
  const [saved, setSaved] = useState(null)
  const input = useRef(null)
  const button = useRef(null)
  const refocus = useRef(false)
  const errorId = useId()
  const editing = draft !== null
  const shown = saved ?? title

  useEffect(() => setSaved(null), [title])
  useEffect(() => {
    if (editing) {
      input.current?.focus({ preventScroll: true })
      input.current?.select()
    } else if (refocus.current) {
      refocus.current = false
      button.current?.focus({ preventScroll: true })
    }
  }, [editing])

  if (!onRename) return <span className={`ct-text pv ${className}`} title={privacy ? undefined : shown}>{shown}</span>

  const close = (keyboard) => {
    refocus.current = keyboard
    setDraft(null)
    setError(null)
  }
  const save = async (keyboard) => {
    if (busy || !editing) return
    if (renameState(shown, draft).state !== 'saveable') return close(keyboard)
    const name = cleanName(draft)
    setBusy(true)
    try {
      await onRename(name)
      setSaved(name)
      close(keyboard)
    } catch (err) {
      setError(errorCopy(err))
    } finally {
      setBusy(false)
    }
  }

  if (!editing) {
    return (
      <button ref={button} type="button" data-chat-title className={`ct-button ${className}`}
        title={privacy ? 'Rename chat' : `${shown} - click to rename`}
        aria-label={`Rename chat: ${shown}`} onClick={() => setDraft(shown)}>
        <span className="ct-text pv">{shown}</span>
      </button>
    )
  }
  return (
    <span className={`ct-edit ${className}`} onPointerDown={(event) => event.stopPropagation()}
      onDoubleClick={(event) => event.stopPropagation()}>
      <input ref={input} className="ct-input" value={draft} readOnly={busy} spellCheck={false}
        aria-label="Chat name" aria-invalid={error ? 'true' : undefined} aria-describedby={error ? errorId : undefined}
        onChange={(event) => { setDraft(event.target.value); setError(null) }}
        // A refused name waits for an answer instead of being sent again.
        onBlur={() => { if (!error) save(false) }}
        onKeyDown={(event) => {
          if (event.nativeEvent.isComposing) return
          if (event.key === 'Enter') { event.preventDefault(); save(true) }
          if (event.key === 'Escape') { event.preventDefault(); event.stopPropagation(); if (!busy) close(true) }
        }} />
      {error && <span id={errorId} className="ct-error" role="alert">{error}</span>}
    </span>
  )
}

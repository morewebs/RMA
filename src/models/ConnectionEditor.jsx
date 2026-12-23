// The small dialogs of one connection: its name, its key, and removing it.

import { useEffect, useRef, useState } from 'react'
import { CaretLeft, X } from '@phosphor-icons/react'
import { usePhoneLayout } from '../phone-layout.js'
import { useBack } from '../use-back.js'
import { useDialog } from '../dialog-focus.js'
import { errorCopy } from '../error-copy.js'
import { ChatGPTUsageLink } from '../AppAccounts.jsx'
import { isChatGpt } from './connections.js'

/**
 * `kind` is rename, key, remove or disclosure. `onSave(value)` may reject: the
 * dialog stays open with the reason, and nothing typed is lost.
 */
export default function ConnectionEditor({ kind, connection, appName = null, onSave, onClose }) {
  const confirm = kind === 'remove' || kind === 'disclosure'
  const screen = usePhoneLayout() && !confirm
  const [value, setValue] = useState(kind === 'rename' ? connection.name : '')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState(null)
  const panelRef = useRef(null)
  const first = useRef(null)
  const alive = useRef(true)
  const close = () => { if (!busy) onClose() }
  useBack(true, close)
  useDialog(panelRef, close)
  useEffect(() => {
    alive.current = true
    first.current?.focus()
    if (kind === 'rename') first.current?.select?.()
    return () => { alive.current = false }
  }, [kind])

  const plan = isChatGpt(connection)
  const copy = {
    rename: { title: 'Rename connection', action: 'Save name' },
    key: { title: connection.has_key ? 'Replace key' : 'Add a key', action: 'Save and test' },
    remove: { title: `Remove ${connection.name}?`, action: 'Remove' },
    disclosure: { title: 'Use ChatGPT in more Apps?', action: `Turn on for ${appName}` },
  }[kind]
  const empty = !confirm && !value.trim()

  const submit = async (event) => {
    event.preventDefault()
    if (busy || empty) return
    setBusy(true)
    setError(null)
    try {
      await onSave(value.trim())
    } catch (err) {
      if (!alive.current) return
      setError(errorCopy(err))
      setBusy(false)
    }
  }

  return (
    <div className="dv-modal-backdrop dv-hm-stack dv-apps-editor-backdrop" onMouseDown={(event) => {
      // A pasted key is not worth losing to a stray click.
      if (event.target === event.currentTarget && !(kind === 'key' && value)) close()
    }}>
      <form
        className="dv-modal dv-apps-editor"
        data-confirm={confirm || undefined}
        role="dialog"
        aria-modal="true"
        aria-label={copy.title}
        ref={panelRef}
        tabIndex={-1}
        onSubmit={submit}
      >
        <div className="dv-modal-head">
          {screen && <button type="button" className="dv-modal-close screen-back" aria-label="Back" onClick={close} disabled={busy}><CaretLeft /></button>}
          <h2 className="dv-modal-title">{copy.title}</h2>
          {!screen && <button type="button" className="dv-modal-close" aria-label="Close" onClick={close} disabled={busy}><X size={14} /></button>}
        </div>

        {kind === 'rename' && (
          <label className="dv-host">
            Name
            <input ref={first} value={value} onChange={(event) => setValue(event.target.value)} disabled={busy} autoComplete="off" spellCheck={false} />
          </label>
        )}
        {kind === 'key' && (
          <>
            <label className="dv-host">
              Key for {connection.name}
              <input ref={first} type="password" value={value} onChange={(event) => setValue(event.target.value)} disabled={busy} autoComplete="new-password" spellCheck={false} />
            </label>
            <p className="dv-modal-hint">RMA keeps it on this machine and never shows it again. The test sends up to two short messages, which may cost a little.</p>
          </>
        )}
        {kind === 'remove' && (
          <p className="dv-modal-hint">
            {plan
              ? <>This signs <b className="pv">{connection.account_label ?? connection.name}</b> out on this machine. Its chats stay, but need it signed in again to continue.</>
              : <>{connection.has_key ? 'Its key is deleted from this machine. ' : ''}Chats that use it stay, and ask you to choose another model.</>}
          </p>
        )}
        {kind === 'disclosure' && (
          <div className="mdl-disclosure">
            <p>What you do in these Apps counts as RMA in ChatGPT, against your plan&apos;s normal limits.</p>
            <p>OpenAI&apos;s terms cover the app you connected, which is RMA. OpenAI could stop RMA from using your plan in several Apps, or pause RMA&apos;s ChatGPT sign-in.</p>
            <ChatGPTUsageLink />
          </div>
        )}

        {error && <p className="dv-error" role="alert">{error}</p>}
        <div className="dv-actions">
          {!screen && <button type="button" className="dv-act" ref={confirm ? first : null} onClick={close} disabled={busy}>Cancel</button>}
          <button type="submit" className={`dv-act ${kind === 'remove' ? 'dv-apps-danger' : 'dv-apps-primary'}`} disabled={busy || empty}>
            {busy ? (kind === 'remove' ? 'Removing…' : 'Saving…') : copy.action}
          </button>
        </div>
      </form>
    </div>
  )
}

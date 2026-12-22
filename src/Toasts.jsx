// The cards in the corner of a console window. It draws the queue in
// toasts.js over the page, so a card arriving moves nothing underneath.

import { useEffect, useSyncExternalStore } from 'react'
import { X } from '@phosphor-icons/react'
import { canOpenChat, openChat } from './features/notify/notify.js'
import { t } from './i18n/index.js'
import { toastStore } from './toasts.js'
import './toasts.css'

function Card({ toast }) {
  const dismiss = () => {
    toastStore.release('focus')
    toastStore.dismiss(toast.id)
  }
  const Body = toast.render
  const act = (run) => () => {
    dismiss()
    run?.()
  }
  return (
    <div className={toast.leaving ? 'tst-slot is-leaving' : 'tst-slot'} inert={toast.leaving}>
      <div className="tst-clip">
        <div className="tst-card" data-tone={toast.tone ?? undefined}>
          {Body ? <Body toast={toast} dismiss={dismiss} /> : (
            <>
              <div className="tst-text">
                {toast.from && <span className="tst-from">{toast.from}</span>}
                <span className="tst-title pv">{toast.title}</span>
                {toast.body && <span className="tst-body pv">{toast.body}</span>}
                {(toast.actions || (toast.chatId && canOpenChat())) && (
                  <span className="tst-actions">
                    {toast.chatId && canOpenChat() && (
                      <button type="button" className="tst-action" onClick={act(() => openChat(toast.chatId))}>{t('Open chat')}</button>
                    )}
                    {toast.actions?.map((action) => (
                      <button type="button" className="tst-action" key={action.label} onClick={act(action.run)}>{action.label}</button>
                    ))}
                  </span>
                )}
              </div>
              <button type="button" className="tst-close" title={t('Dismiss')} aria-label={t('Dismiss')} onClick={dismiss}>
                <X size={12} weight="bold" />
              </button>
            </>
          )}
        </div>
      </div>
    </div>
  )
}

export default function Toasts() {
  const toasts = useSyncExternalStore(toastStore.subscribe, toastStore.read, toastStore.read)

  useEffect(() => {
    const read = () => (document.hidden ? toastStore.hold('hidden') : toastStore.release('hidden'))
    read()
    document.addEventListener('visibilitychange', read)
    return () => document.removeEventListener('visibilitychange', read)
  }, [])

  // Always in the document, so a screen reader hears what is added to it.
  return (
    <div
      className="tst-stack"
      role="status"
      aria-live="polite"
      onPointerEnter={() => toastStore.hold('pointer')}
      onPointerLeave={() => toastStore.release('pointer')}
      onFocus={() => toastStore.hold('focus')}
      onBlur={(event) => { if (!event.currentTarget.contains(event.relatedTarget)) toastStore.release('focus') }}
    >
      {toasts.map((toast) => <Card key={toast.id} toast={toast} />)}
    </div>
  )
}

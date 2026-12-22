import { useEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { X } from '@phosphor-icons/react'
import { CONTRIBUTORS_PAGE, createClickCounter, creditCards, insideInset, modalHost } from './credits.js'
import { useDialog } from './dialog-focus.js'
import { t } from './i18n/index.js'
import { openExternal } from './platform.js'
import './devices.css'
import './credits.css'

const roleLine = (role) => {
  if (role === 'founder') return t('Founder')
  if (role === 'ai') return t('AI pair programmer')
  if (role === 'you') return t('And you, for using RMA.')
  return t('Contributor')
}

export default function CreditsModal({ onClose }) {
  const panelRef = useRef(null)
  useDialog(panelRef, onClose)
  return createPortal(
    <div className="dv-modal-backdrop cr-backdrop" onMouseDown={(e) => { if (e.target === e.currentTarget) onClose() }}>
      <div className="dv-modal" ref={panelRef} tabIndex={-1} role="dialog" aria-modal="true" aria-label={t('Credits')}>
        <div className="dv-modal-head">
          <h2 className="dv-modal-title">{t('Credits')}</h2>
          <button type="button" className="dv-modal-close" onClick={onClose} aria-label={t('Close')}>
            <X size={14} weight="bold" />
          </button>
        </div>
        <ul className="cr-cards">
          {creditCards(null).map((card, index) => (
            <li key={card.id} className="cr-card" style={{ '--cr-order': index }}>
              {card.name && <div className="pn-name">{card.name}</div>}
              <div className="pn-detail">{roleLine(card.role)}</div>
            </li>
          ))}
        </ul>
        <p className="pn-detail">{t('The other contributors are listed on GitHub. This version does not load them into the app.')}</p>
        <div className="cr-actions">
          <button type="button" className="pn-btn" onClick={() => openExternal(CONTRIBUTORS_PAGE).catch(() => {})}>{t('See contributors')}</button>
          <button type="button" className="pn-btn" onClick={onClose}>{t('Close')}</button>
        </div>
      </div>
    </div>,
    modalHost(document),
  )
}

/** The product name, which opens the credits when clicked seven times. */
export function SecretMark({ children }) {
  const [open, setOpen] = useState(false)
  const ref = useRef(null)
  const counter = useRef(null)
  counter.current ??= createClickCounter()

  // A click anywhere else starts the count again.
  useEffect(() => {
    const away = (event) => {
      if (!ref.current?.contains(event.target)) counter.current.press(performance.now(), false)
    }
    document.addEventListener('pointerdown', away, true)
    return () => document.removeEventListener('pointerdown', away, true)
  }, [])

  const press = (event) => {
    if (event.button !== 0) return
    const inside = insideInset(event.clientX, event.clientY, ref.current.getBoundingClientRect())
    if (counter.current.press(performance.now(), inside)) setOpen(true)
  }

  return (
    <>
      <span ref={ref} className="cr-mark" onPointerDown={press}>{children}</span>
      {open && <CreditsModal onClose={() => setOpen(false)} />}
    </>
  )
}

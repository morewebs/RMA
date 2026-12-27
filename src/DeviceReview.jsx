// The devices that joined the account since this one last looked. Most are
// the user's own, so one press keeps them all; a stranger is removed on its
// own row first.

import { useEffect, useId, useLayoutEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { Check, Desktop, DeviceMobile, Globe } from '@phosphor-icons/react'
import MotionFold from './MotionFold.jsx'
import { isPhone, kindLabel, platformLabel } from './cloud.js'
import { useDialog } from './dialog-focus.js'
import { usePhoneLayout } from './phone-layout.js'
import { usePhoneSheet } from './phone/sheet.js'
import { fitTriggerPicker } from './picker-anchor.js'
import { useBack } from './use-back.js'
import './pickermenu.css'
import './panels.css'

const DAY = { month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' }
const thisYear = new Intl.DateTimeFormat(undefined, DAY)
const otherYear = new Intl.DateTimeFormat(undefined, { ...DAY, year: 'numeric' })

function lastSeen(device) {
  if (device.online) return 'Online now'
  if (!device.last_seen_at) return 'Offline'
  const at = new Date(device.last_seen_at * 1000)
  const format = at.getFullYear() === new Date().getFullYear() ? thisYear : otherYear
  return `Last active ${format.format(at)}`
}

const recency = (device) => device.online ? Infinity : device.last_seen_at ?? 0

/** The most recent first, in the order they had when the list opened. */
function useSteadyOrder(devices) {
  const [order] = useState(() => new Map(
    [...devices].sort((a, b) => recency(b) === recency(a) ? 0 : recency(b) - recency(a)).map(({ id }, i) => [id, i]),
  ))
  const place = ({ id }) => order.get(id) ?? order.size
  return [...devices].sort((a, b) => place(a) - place(b))
}

function DeviceRow({ device, confirming, removing, error, onAsk, onKeep, onRemove }) {
  const id = useId()
  const askRef = useRef(null)
  const asked = useRef(false)
  // Keep gives the keyboard back to the row it came from, unless another row
  // is being asked about by now.
  useLayoutEffect(() => {
    if (asked.current && !confirming && !document.activeElement?.closest('.cn-confirm:not([inert] *)')) askRef.current?.focus()
    asked.current = confirming
  }, [confirming])
  const Icon = isPhone(device) ? DeviceMobile : device.kind === 'web' ? Globe : Desktop
  const kind = kindLabel(device)
  const about = [kind, device.kind !== 'web' && platformLabel(device.platform), `ID ${device.id.slice(-6)}`]
  return (
    <li>
      <div className="cn-device" title={about.filter(Boolean).join('\n')}>
        <Icon size={16} role="img" aria-label={kind} />
        <span className="cn-device-text">
          <span className="cn-device-name pv" id={`${id}-name`}>{device.name}</span>
          <span className="nc-item-sub">{lastSeen(device)}</span>
        </span>
        <button type="button" className="cn-remove" ref={askRef} aria-describedby={`${id}-name`}
          aria-expanded={confirming} aria-controls={`${id}-confirm`} disabled={removing !== null}
          onClick={onAsk}>
          Remove
        </button>
      </div>
      <MotionFold id={`${id}-confirm`} open={confirming}>
        {confirming && (
          <div className="cn-confirm">
            <p>This device will lose access to your Cloud machines and chats.</p>
            <div className="cn-confirm-actions">
              <button type="button" className="pn-btn pn-btn--compact" autoFocus disabled={removing !== null}
                onClick={onKeep}>
                Keep
              </button>
              <button type="button" className="pn-btn pn-btn--compact pn-btn--danger" aria-describedby={`${id}-name`}
                disabled={removing !== null} onClick={onRemove}>
                {removing === device.id ? 'Removing…' : 'Remove device'}
              </button>
            </div>
            {error && <p className="cn-device-error" role="alert">{error}</p>}
          </div>
        )}
      </MotionFold>
    </li>
  )
}

export default function DeviceReview({ devices, anchor, confirming, removing, error, onConfirm, onRemove, onKeepAll, onClose }) {
  const phone = usePhoneLayout()
  const titleId = useId()
  const panelRef = useRef(null)
  const latestClose = useRef(onClose)
  latestClose.current = onClose
  const rows = useSteadyOrder(devices)

  useBack(true, onClose)
  usePhoneSheet(panelRef, onClose, phone)
  // The panel itself takes the keyboard, so no Remove is one Enter away. This
  // stands before the dialog's own effects, which leave a held focus alone.
  useLayoutEffect(() => { panelRef.current?.focus({ preventScroll: true }) }, [])
  useDialog(panelRef, onClose)

  // A removed row takes its focused button with it.
  useEffect(() => {
    if (document.activeElement === document.body) panelRef.current?.focus({ preventScroll: true })
  }, [devices.length])

  useLayoutEffect(() => {
    const panel = panelRef.current
    if (!panel || phone) return undefined
    const fit = () => {
      panel.style.maxHeight = ''
      const at = fitTriggerPicker(anchor.current?.getBoundingClientRect(), panel.getBoundingClientRect(),
        { width: window.innerWidth, height: window.innerHeight, offsetTop: 0, offsetLeft: 0 })
      if (!at) return
      panel.style.left = `${at.left}px`
      panel.style.top = `${at.top}px`
      panel.style.maxHeight = `min(560px, ${at.maxHeight}px)`
    }
    fit()
    const away = (event) => { if (!panel.contains(event.target)) latestClose.current() }
    window.addEventListener('resize', fit)
    window.addEventListener('mousedown', away)
    return () => {
      panel.removeAttribute('style')
      window.removeEventListener('resize', fit)
      window.removeEventListener('mousedown', away)
    }
  }, [anchor, phone])

  return createPortal((
    <div className={`nc-menu nc-menu--wide cn-review${phone ? ' is-phone' : ''}`} role="dialog" aria-modal="true"
      aria-labelledby={titleId} tabIndex={-1} ref={panelRef}>
      <header className="cn-review-head">
        <h2 id={titleId}>{devices.length === 1 ? 'New device' : 'New devices'}</h2>
        <p>On your account. {devices.length === 1 ? 'Remove it if it isn’t yours.' : 'Remove any that aren’t yours.'}</p>
      </header>
      <ul className="nc-items cn-devices">
        {rows.map((device) => (
          <DeviceRow key={device.id} device={device} confirming={confirming === device.id} removing={removing}
            error={error?.id === device.id ? error.text : null}
            onAsk={() => onConfirm(device.id)} onKeep={() => onConfirm(null)} onRemove={() => onRemove(device.id)} />
        ))}
      </ul>
      <div className="nc-footer">
        <button type="button" disabled={removing !== null} onClick={onKeepAll}>
          <Check size={16} aria-hidden="true" />
          {devices.length === 1 ? 'This is mine' : 'These are all mine'}
        </button>
      </div>
    </div>
  ), document.body)
}

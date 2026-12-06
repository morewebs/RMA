import { memo, useEffect, useRef, useState } from 'react'
import {
  Check, CopySimple, DeviceMobile, Monitor, QrCode, Timer,
} from '@phosphor-icons/react'
import LoadingIndicator from './LoadingIndicator.jsx'
import { pairedLabel, pairingApi, pairingError, phoneName, remainingLabel } from './pairing.js'
import { qrRows } from './qr.js'
import './pairing.css'

const api = pairingApi()
const POLL_MS = 3000
const QUIET = 4

const GuestCode = memo(function GuestCode({ url }) {
  let rows
  try {
    rows = qrRows(url)
  } catch {
    return <div className="guest-code guest-code--fallback">Use the pairing link instead.</div>
  }
  const side = rows.length + QUIET * 2
  const path = rows.flatMap((row, y) => row.flatMap((on, x) => on ? [`M${x + QUIET},${y + QUIET}h1v1h-1z`] : [])).join('')
  return (
    <svg className="guest-code" viewBox={`0 0 ${side} ${side}`} role="img" aria-label="Guest pairing QR code">
      <rect width={side} height={side} fill="#fff" />
      <path d={path} fill="#111" shapeRendering="crispEdges" />
    </svg>
  )
})

export default function PairingSection() {
  const [snapshot, setSnapshot] = useState(null)
  const [live, setLive] = useState(null)
  const [now, setNow] = useState(Date.now)
  const [busy, setBusy] = useState(null)
  const [error, setError] = useState(null)
  const [listError, setListError] = useState(null)
  const [status, setStatus] = useState(null)
  const [copied, setCopied] = useState(false)
  const [showLink, setShowLink] = useState(false)
  const [confirm, setConfirm] = useState(null)
  const [allowWorkspace, setAllowWorkspace] = useState(false)
  const actionFocus = useRef(null)
  const scanHeading = useRef(null)
  const consentInput = useRef(null)
  const rosterHeading = useRef(null)
  const guests = snapshot?.phones

  useEffect(() => {
    if (busy) return undefined
    let disposed = false
    let timer
    const read = async () => {
      try {
        const next = await api.phones()
        if (disposed) return
        setSnapshot(next)
        setListError(null)
        if (live && !next.invite_active) {
          const joined = next.phones.find((phone) => !live.known.has(phone.id))
          setStatus(joined ? { phone: phoneName(joined.name) }
            : { message: 'This code is no longer active. Create a new one to connect a phone.' })
          setLive(null)
        }
      } catch (err) {
        if (!disposed) setListError(pairingError(err))
      } finally {
        if (!disposed) timer = setTimeout(read, POLL_MS)
      }
    }
    read()
    return () => {
      disposed = true
      clearTimeout(timer)
    }
  }, [busy, live])

  useEffect(() => {
    if (!live) return undefined
    const tick = setInterval(() => setNow(Date.now()), 1000)
    return () => clearInterval(tick)
  }, [live])

  const clock = live && remainingLabel(live.expires_at, now)
  const active = live && clock !== 'Expired'
  useEffect(() => {
    if (busy || !actionFocus.current) return
    const target = actionFocus.current === 'scan' ? scanHeading : consentInput
    actionFocus.current = null
    target.current?.focus()
  }, [busy, active])

  async function change(action, id) {
    setBusy(action)
    setError(null)
    setStatus(null)
    try {
      const answer = await api[action](id)
      setSnapshot(answer)
      setListError(null)
      if (action === 'start') {
        setAllowWorkspace(false)
        actionFocus.current = 'scan'
        setCopied(false)
        setShowLink(false)
        setNow(Date.now())
        setLive({ ...answer, known: new Set(answer.phones.map((phone) => phone.id)) })
      } else if (action === 'cancel') {
        actionFocus.current = 'consent'
        setLive(null)
        setStatus({ message: 'Pairing code canceled.' })
      }
    } catch (err) {
      if (action !== 'revoke' || err?.status !== 404) setError({ action, message: pairingError(err) })
    } finally {
      setBusy(null)
    }
  }

  async function copyLink() {
    try {
      await navigator.clipboard.writeText(live.url)
      setCopied(true)
    } catch {
      setShowLink(true)
    }
  }

  return (
    <>
      <section className="guest-access" aria-labelledby="guest-heading">
        <div className={active ? 'guest-pair guest-pair--scan' : 'guest-pair'}>
          <div className="guest-pair-body">
            <h2 id="guest-heading" ref={scanHeading} tabIndex={active ? -1 : undefined}>
              {active ? 'Scan with your phone’s camera' : 'Pair a phone'}
            </h2>
            {active ? (
              <>
                <p>Open the link on your phone and choose <strong>Connect phone</strong>.</p>
                <div className="guest-clock">
                  <Timer size={15} aria-hidden="true" /> {clock}
                </div>
                {snapshot && !snapshot.relay_online && <p role="status">Reconnecting to the relay…</p>}
                <div className="guest-actions">
                  <button type="button" className="pn-btn" disabled={!!busy} onClick={copyLink}>
                    {copied ? <Check size={15} /> : <CopySimple size={15} />} {copied ? 'Link copied' : 'Copy link'}
                  </button>
                  <button type="button" className="pn-btn" disabled={!!busy} onClick={() => change('cancel')}>
                    Cancel code
                  </button>
                </div>
                {showLink && (
                  <input className="guest-link pv" aria-label="Pairing link" readOnly value={live.url}
                    onFocus={(event) => event.target.select()} />
                )}
              </>
            ) : (
              <p>Open this computer’s chats in your phone’s browser. QR pairing works over any network without signing in.</p>
            )}
            {!active && (
              <div className="guest-pair-side">
                <label className="guest-workspace-consent">
                  <input ref={consentInput} type="checkbox" checked={allowWorkspace} aria-describedby="guest-consent-note"
                    onChange={(event) => setAllowWorkspace(event.target.checked)} />
                  <span>
                    Allow this phone to read and send messages to local chats.
                    <small id="guest-consent-note">Only pair a phone you trust.</small>
                  </span>
                </label>
                <button type="button" className="pn-btn guest-primary" aria-busy={busy === 'start'}
                  disabled={!!busy || !allowWorkspace} onClick={() => change('start')}>
                  <span className="guest-primary-label" aria-hidden={busy === 'start'}>
                    <QrCode size={16} aria-hidden="true" /> {live ? 'Create a new code' : 'Create pairing code'}
                  </span>
                  {busy === 'start' && <span role="status">Creating code…</span>}
                </button>
              </div>
            )}
          </div>
          <div className="guest-visual">
            {active && <GuestCode url={live.url} />}
            {!active && (
              <div className="guest-diagram" aria-hidden="true">
                <span className="guest-endpoint"><Monitor size={34} weight="light" /></span>
                <span className="guest-signal"><QrCode size={19} /></span>
                <span className="guest-endpoint"><DeviceMobile size={32} weight="light" /></span>
              </div>
            )}
          </div>
        </div>
        <div className="guest-invite-feedback">
          <p className={status?.phone ? 'guest-feedback guest-success' : 'guest-feedback'} role="status">
            {status?.phone ? <><Check size={16} aria-hidden="true" /> <span><span className="pv">{status.phone}</span> paired with this computer.</span></> : status?.message}
          </p>
          {error && error.action !== 'revoke' && <p className="guest-feedback guest-error" role="alert">{error.message}</p>}
        </div>
      </section>

      <section className="guest-roster" aria-labelledby="paired-phones-heading">
        <div className="guest-roster-head">
          <h2 id="paired-phones-heading" tabIndex={-1} ref={rosterHeading}>Paired phones</h2>
          {guests?.length > 0 && !listError && (
            <span className="guest-status">
              <span className={`dv-dot dv-dot--${snapshot.relay_online ? 'online' : 'offline'}`} />
              {snapshot.relay_online ? 'Relay connected' : 'Relay disconnected'}
            </span>
          )}
          <p>Browsers with access to this computer.</p>
        </div>
        {error?.action === 'revoke' && <p className="guest-feedback guest-error" role="alert">{error.message}</p>}
        {listError ? <p className="guest-feedback guest-error" role="alert">{listError}</p>
          : snapshot?.notice ? <p className="guest-feedback" role="status">{snapshot.notice}</p>
          : !guests ? <LoadingIndicator label="Loading paired phones" size="small" />
          : guests.length === 0 ? <p className="guest-empty">No paired phones yet.</p> : null}
        {guests?.length > 0 && (
          <ul className="guest-list">
            {guests.map((phone) => (
              <li key={phone.id} className="mobile-device">
                <span className="mobile-device-icon"><DeviceMobile size={19} aria-hidden="true" /></span>
                <span className="mobile-device-copy">
                  <span className="mobile-device-name pv">{phoneName(phone.name)}</span>
                  <span className="mobile-device-detail">{pairedLabel(phone, Date.now())}</span>
                </span>
                <span className="guest-actions"
                  onBlur={(event) => {
                    if (!event.currentTarget.contains(event.relatedTarget)) setConfirm(null)
                  }}
                  onKeyDown={(event) => {
                    if (event.key === 'Escape' && confirm === phone.id) {
                      event.stopPropagation()
                      event.currentTarget.firstElementChild?.focus()
                      setConfirm(null)
                    }
                  }}>
                  <button type="button" className="pn-btn" disabled={!!busy}
                    onClick={() => setConfirm(confirm === phone.id ? null : phone.id)}>
                    {confirm === phone.id ? 'Keep' : 'Remove'}
                  </button>
                  {confirm === phone.id && (
                    <button type="button" className="pn-btn pn-btn--danger" disabled={!!busy}
                      onClick={() => {
                        rosterHeading.current?.focus()
                        setConfirm(null)
                        change('revoke', phone.id)
                      }}>Remove access</button>
                  )}
                </span>
              </li>
            ))}
          </ul>
        )}
      </section>
    </>
  )
}

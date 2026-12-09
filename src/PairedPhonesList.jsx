import { useCallback, useEffect, useRef, useState } from 'react'
import { Check, DeviceMobile, QrCode, X } from '@phosphor-icons/react'
import LoadingIndicator from './LoadingIndicator.jsx'
import { pairedLabel, phoneName } from './pairing.js'
import { armAfter, armRow, clearRow, rowIsArmed } from './row-confirm.js'

export default function PairedPhonesList({
  guests,
  relayOnline,
  notice,
  listError,
  revokeError,
  status,
  active,
  clock,
  busy,
  revokingId,
  justPairedId,
  now,
  onRevoke,
  onOpenPairing,
  onDismissStatus,
  rosterHeadingRef,
}) {
  const [armedId, setArmedId] = useState(null)
  const armedRef = useRef(armedId)
  armedRef.current = armedId
  const observerRef = useRef(null)
  const triggerRefs = useRef(new Map())

  const disarm = useCallback((restoreId = null) => {
    setArmedId(() => clearRow())
    if (restoreId != null) {
      requestAnimationFrame(() => triggerRefs.current.get(restoreId)?.focus())
    }
  }, [])

  // Disarm if the armed row scrolls out of view so a forgotten first press
  // cannot sit waiting off-screen.
  const armedGroupRef = useCallback((el) => {
    observerRef.current?.disconnect()
    observerRef.current = null
    if (!el) return
    el.querySelector('[data-keep-btn]')?.focus({ preventScroll: true })
    if (typeof IntersectionObserver === 'undefined') return
    const observer = new IntersectionObserver((entries) => {
      if (!entries.some((entry) => !entry.isIntersecting)) return
      setArmedId((current) => armAfter(current, armedRef.current, { visible: false }))
    })
    observer.observe(el)
    observerRef.current = observer
  }, [])

  useEffect(
    () => () => {
      observerRef.current?.disconnect()
      observerRef.current = null
    },
    [],
  )

  const count = guests?.length ?? 0
  const emptyList = guests?.length === 0 && !listError
  const showStatus = !listError && Boolean(status)

  return (
    <section className="mobile-section" aria-labelledby="paired-phones-heading">
      <div className="mobile-section-head">
        <div className="mobile-section-lead">
          <h2 id="paired-phones-heading" tabIndex={-1} ref={rosterHeadingRef}>
            Paired phones
          </h2>
          {count > 0 && !listError && (
            <span className="mobile-status">
              <span
                className={`dv-dot dv-dot--${relayOnline ? 'online' : 'offline'}`}
                aria-hidden="true"
              />
              {relayOnline ? 'Relay connected' : 'Relay disconnected'}
            </span>
          )}
        </div>

        <button
          type="button"
          className={`mobile-pair-trigger${active ? ' is-live' : emptyList ? ' is-emphasized' : ''}`}
          aria-haspopup="dialog"
          onClick={onOpenPairing}
        >
          {active ? (
            <>
              <span className="dv-dot dv-dot--waiting" aria-hidden="true" />
              <span>Show code</span>
              <span className="mobile-trigger-clock">
                {clock?.replace(/^Expires in /, '')}
              </span>
            </>
          ) : (
            <>
              <QrCode size={14} aria-hidden="true" />
              <span>Pair a phone</span>
            </>
          )}
        </button>
      </div>

      {showStatus && (
        <div className="mobile-inline-status" role="status">
          <span className="mobile-inline-status-copy">
            {status.phone ? (
              <>
                <Check size={14} weight="bold" className="mobile-check-icon" aria-hidden="true" />
                <span>
                  <span className="pv">{status.phone}</span> paired with this computer.
                </span>
              </>
            ) : (
              status.message
            )}
          </span>
          <button
            type="button"
            className="mobile-inline-dismiss"
            aria-label="Dismiss notice"
            onClick={onDismissStatus}
          >
            <X size={13} aria-hidden="true" />
          </button>
        </div>
      )}

      {revokeError && (
        <p className="mobile-inline-error" role="alert">
          {revokeError}
        </p>
      )}

      {listError ? (
        <p className="mobile-inline-error mobile-inline-error--list" role="alert">
          {listError}
        </p>
      ) : notice ? (
        <p className="mobile-inline-note" role="status">
          {notice}
        </p>
      ) : !guests ? (
        <div className="mobile-list-state">
          <LoadingIndicator label="Loading paired phones" size="small" />
        </div>
      ) : guests.length === 0 ? (
        <div className="mobile-list-empty">
          <p className="mobile-empty-title">No paired phones yet.</p>
          <p className="mobile-empty-detail">
            Create a pairing code to open local chats in a phone browser.
          </p>
        </div>
      ) : (
        <ul className="mobile-roster-list">
          {guests.map((phone) => {
            const armed = rowIsArmed(armedId, phone.id)
            const removing = revokingId === phone.id
            const recent = justPairedId != null && justPairedId === phone.id

            return (
              <li
                key={phone.id}
                className={`mobile-device${armed ? ' is-armed' : ''}${recent ? ' is-recent' : ''}`}
              >
                <DeviceMobile className="mobile-device-glyph" size={17} aria-hidden="true" />
                <span className="mobile-device-copy">
                  <span className="mobile-device-name pv">{phoneName(phone.name)}</span>
                  <span className="mobile-device-detail">{pairedLabel(phone, now)}</span>
                </span>

                {armed ? (
                  <span
                    ref={armedGroupRef}
                    className="mobile-row-confirm"
                    onBlur={(event) => {
                      if (!event.currentTarget.contains(event.relatedTarget)) {
                        setArmedId((current) => armAfter(current, phone.id, { focused: false }))
                      }
                    }}
                    onKeyDown={(event) => {
                      if (event.key === 'Escape') {
                        event.preventDefault()
                        event.stopPropagation()
                        disarm(phone.id)
                      }
                    }}
                  >
                    <button
                      type="button"
                      data-keep-btn
                      className="mobile-row-btn"
                      disabled={!!busy}
                      onClick={() => disarm(phone.id)}
                    >
                      Keep
                    </button>
                    <button
                      type="button"
                      className="mobile-row-btn pn-btn--danger"
                      disabled={!!busy}
                      onMouseDown={(event) => event.preventDefault()}
                      onClick={() => {
                        rosterHeadingRef.current?.focus()
                        setArmedId(() => clearRow())
                        onRevoke(phone.id)
                      }}
                    >
                      Remove access
                    </button>
                  </span>
                ) : (
                  <button
                    type="button"
                    ref={(el) => {
                      if (el) triggerRefs.current.set(phone.id, el)
                      else triggerRefs.current.delete(phone.id)
                    }}
                    className="mobile-row-btn mobile-row-btn--quiet"
                    disabled={!!busy}
                    onClick={() => setArmedId((current) => armRow(current, phone.id))}
                  >
                    {removing ? 'Removing…' : 'Remove'}
                  </button>
                )}
              </li>
            )
          })}
        </ul>
      )}
    </section>
  )
}

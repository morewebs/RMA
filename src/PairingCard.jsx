import { useEffect, useState } from 'react'
import { Check, CopySimple, Eye, Timer } from '@phosphor-icons/react'
import GuestQrCode from './GuestQrCode.jsx'

const COPIED_RESET_MS = 2500
// Static placeholder pattern shown blurred until the user explicitly clicks to mint a code.
const PREVIEW_QR_DATA = 'https://rma.moreweb.space/pair/preview-placeholder'

export default function PairingCard({
  active,
  live,
  clock,
  remainingFraction,
  urgent,
  relayOnline,
  hasSnapshot,
  busy,
  inviteError,
  onStart,
  onCancel,
  scanHeadingRef,
  revealButtonRef,
}) {
  const [copied, setCopied] = useState(false)
  const [showLink, setShowLink] = useState(false)

  useEffect(() => {
    setCopied(false)
    setShowLink(false)
  }, [live?.url, active])

  useEffect(() => {
    if (!copied) return undefined
    const timer = setTimeout(() => setCopied(false), COPIED_RESET_MS)
    return () => clearTimeout(timer)
  }, [copied])

  async function copyLink() {
    try {
      await navigator.clipboard.writeText(live.url)
      setCopied(true)
    } catch {
      setShowLink(true)
    }
  }

  const creating = busy === 'start'
  const progressScale = Math.max(0, Math.min(1, remainingFraction))

  return (
    <section className="pair-block" aria-labelledby="guest-heading">
      <div className="pair-block-copy">
        <div className="pair-block-head">
          <h2 id="guest-heading" ref={scanHeadingRef} tabIndex={active ? -1 : undefined}>
            {active ? 'Scan with your phone’s camera' : 'Pair a phone'}
          </h2>
          {active ? (
            <p className="pair-block-text">
              Open the link on your phone and choose <strong>Connect phone</strong>.
            </p>
          ) : (
            <p className="pair-block-text">
              Open this computer’s chats in your phone’s browser over any network without signing in.
            </p>
          )}
        </div>

        {active ? (
          <div className="pair-live-meta">
            <div className={urgent ? 'pair-timer is-urgent' : 'pair-timer'}>
              <div className="pair-timer-row">
                <Timer size={14} aria-hidden="true" />
                <span>{clock}</span>
              </div>
              <div className="pair-timer-track" aria-hidden="true">
                <span className="pair-timer-fill" style={{ transform: `scaleX(${progressScale})` }} />
              </div>
            </div>

            {hasSnapshot && !relayOnline && (
              <p className="pair-relay-wait" role="status">
                Connection lost. Reconnecting…
              </p>
            )}

            <div className="pair-live-actions">
              <button
                type="button"
                className={copied ? 'pair-action-btn is-copied' : 'pair-action-btn'}
                disabled={!!busy}
                onClick={copyLink}
              >
                {copied ? (
                  <Check size={14} weight="bold" aria-hidden="true" />
                ) : (
                  <CopySimple size={14} aria-hidden="true" />
                )}
                <span>{copied ? 'Link copied' : 'Copy link'}</span>
              </button>
              <button
                type="button"
                className="pair-action-btn pair-action-btn--quiet"
                disabled={!!busy}
                onClick={onCancel}
              >
                Cancel
              </button>
            </div>

            {showLink && (
              <input
                className="pair-link-field pv"
                aria-label="Pairing link"
                readOnly
                value={live.url}
                onFocus={(event) => event.target.select()}
              />
            )}
          </div>
        ) : (
          <div className="pair-idle-foot">
            <p className="pair-idle-note">Click the QR code to reveal it. Only pair a phone you trust.</p>
            {inviteError && (
              <p className="mobile-inline-error" role="alert">
                {inviteError}
              </p>
            )}
          </div>
        )}
      </div>

      <div className="pair-qr-slot">
        {active ? (
          <div className="pair-qr-plate">
            <GuestQrCode url={live.url} />
          </div>
        ) : (
          <button
            ref={revealButtonRef}
            type="button"
            className="pair-qr-plate pair-qr-reveal"
            aria-busy={creating}
            aria-label={creating ? 'Creating pairing code' : 'Reveal pairing QR code'}
            disabled={!!busy}
            onClick={onStart}
          >
            <GuestQrCode url={PREVIEW_QR_DATA} decorative />
            <span className="pair-qr-veil" aria-hidden="true">
              <span className="pair-qr-pill">
                <Eye size={13} aria-hidden="true" />
                <span>{creating ? 'Creating…' : 'Show QR'}</span>
              </span>
            </span>
          </button>
        )}
      </div>
    </section>
  )
}

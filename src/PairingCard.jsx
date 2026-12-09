import { useEffect, useRef, useState } from 'react'
import { Check, CopySimple, QrCode, Timer, X } from '@phosphor-icons/react'
import GuestQrCode from './GuestQrCode.jsx'
import { useBack } from './use-back.js'
import { useDialog } from './dialog-focus.js'

const COPIED_RESET_MS = 2500

export default function PairingCard({
  active,
  hasExpiredCode,
  live,
  clock,
  remainingFraction,
  urgent,
  relayOnline,
  hasSnapshot,
  busy,
  inviteError,
  allowWorkspace,
  onAllowWorkspaceChange,
  onStart,
  onCancel,
  onClose,
  scanHeadingRef,
  consentInputRef,
}) {
  useBack(true, onClose)
  const panelRef = useRef(null)
  useDialog(panelRef, onClose)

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
    <div
      className="dv-modal-backdrop"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) onClose()
      }}
    >
      <div
        className={active ? 'dv-modal pair-modal pair-modal--scan' : 'dv-modal pair-modal'}
        ref={panelRef}
        tabIndex={-1}
        role="dialog"
        aria-modal="true"
        aria-labelledby="guest-heading"
      >
        <div className="dv-modal-head">
          <h2
            id="guest-heading"
            className="dv-modal-title"
            ref={scanHeadingRef}
            tabIndex={active ? -1 : undefined}
          >
            {active ? 'Scan with your phone’s camera' : 'Pair a phone'}
          </h2>
          <button
            type="button"
            className="dv-modal-close"
            onClick={onClose}
            aria-label="Close"
            title="Close"
          >
            <X size={14} weight="bold" aria-hidden="true" />
          </button>
        </div>

        {active ? (
          <div className="pair-modal-scan">
            <p className="pair-modal-copy">
              Open the link on your phone and choose <strong>Connect phone</strong>.
            </p>

            <div className="pair-modal-qr">
              <GuestQrCode url={live.url} />
            </div>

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
                <span className="dv-dot dv-dot--waiting" aria-hidden="true" />
                Reconnecting to the relay…
              </p>
            )}

            {showLink && (
              <input
                className="pair-link-field pv"
                aria-label="Pairing link"
                readOnly
                value={live.url}
                onFocus={(event) => event.target.select()}
              />
            )}

            <div className="pair-modal-foot pair-modal-foot--scan">
              <button
                type="button"
                data-dialog-initial=""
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
                Cancel code
              </button>
            </div>
          </div>
        ) : (
          <div className="pair-modal-idle">
            <p className="pair-modal-copy">
              Open this computer’s chats in your phone’s browser over any network without signing in.
            </p>

            <label className={allowWorkspace ? 'pair-consent is-checked' : 'pair-consent'}>
              <span className="pair-check-box">
                <input
                  ref={consentInputRef}
                  data-dialog-initial=""
                  type="checkbox"
                  checked={allowWorkspace}
                  aria-describedby="guest-consent-note"
                  onChange={(event) => onAllowWorkspaceChange(event.target.checked)}
                />
                <span className="pair-check-glyph" aria-hidden="true">
                  <Check size={12} weight="bold" />
                </span>
              </span>
              <span className="pair-consent-copy">
                <span className="pair-consent-title">
                  Allow this phone to read and send messages to local chats.
                </span>
                <small id="guest-consent-note" className="pair-consent-note">
                  Only pair a phone you trust.
                </small>
              </span>
            </label>

            {inviteError && (
              <p className="pair-modal-error" role="alert">
                {inviteError}
              </p>
            )}

            <div className="pair-modal-foot">
              <button
                type="button"
                className="pair-action-btn pair-action-btn--quiet"
                onClick={onClose}
              >
                Cancel
              </button>
              <button
                type="button"
                className={allowWorkspace ? 'pair-primary-btn is-ready' : 'pair-primary-btn'}
                aria-busy={creating}
                disabled={!!busy || !allowWorkspace}
                onClick={onStart}
              >
                <span className="pair-primary-label" aria-hidden={creating}>
                  <QrCode size={15} aria-hidden="true" />
                  <span>{hasExpiredCode ? 'Create a new code' : 'Create pairing code'}</span>
                </span>
                {creating && <span role="status">Creating code…</span>}
              </button>
            </div>
          </div>
        )}
      </div>
    </div>
  )
}

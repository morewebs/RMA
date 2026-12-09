import { useCallback, useEffect, useRef } from 'react'
import PairingCard from './PairingCard.jsx'
import PairedPhonesList from './PairedPhonesList.jsx'
import { usePairing } from './use-pairing.js'
import './pairing.css'

export default function PairingSection() {
  const pendingFocus = useRef(null)
  const scanHeading = useRef(null)
  const revealButton = useRef(null)
  const rosterHeading = useRef(null)

  const scheduleFocus = useCallback((target) => {
    pendingFocus.current = target
  }, [])

  const {
    snapshot,
    guests,
    relayOnline,
    live,
    active,
    now,
    clock,
    remainingFraction,
    urgent,
    busy,
    revokingId,
    error,
    listError,
    status,
    justPairedId,
    dismissStatus,
    change,
  } = usePairing({ onFocusTarget: scheduleFocus })

  useEffect(() => {
    if (busy || !pendingFocus.current) return
    const target = pendingFocus.current === 'scan' ? scanHeading : revealButton
    pendingFocus.current = null
    target.current?.focus()
  }, [busy, active])

  const inviteError = error && error.action !== 'revoke' ? error.message : null
  const revokeError = error?.action === 'revoke' ? error.message : null

  return (
    <>
      <PairingCard
        active={active}
        live={live}
        clock={clock}
        remainingFraction={remainingFraction}
        urgent={urgent}
        relayOnline={relayOnline}
        hasSnapshot={Boolean(snapshot)}
        busy={busy}
        inviteError={inviteError}
        onStart={() => change('start')}
        onCancel={() => change('cancel')}
        scanHeadingRef={scanHeading}
        revealButtonRef={revealButton}
      />

      <PairedPhonesList
        guests={guests}
        hasSnapshot={Boolean(snapshot)}
        relayOnline={relayOnline}
        pairingActive={active}
        notice={snapshot?.notice}
        listError={listError}
        revokeError={revokeError}
        status={status}
        busy={busy}
        revokingId={revokingId}
        justPairedId={justPairedId}
        now={now}
        onRevoke={(id) => change('revoke', id)}
        onDismissStatus={dismissStatus}
        rosterHeadingRef={rosterHeading}
      />
    </>
  )
}

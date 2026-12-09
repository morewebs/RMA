import { useCallback, useEffect, useRef, useState } from 'react'
import PairingCard from './PairingCard.jsx'
import PairedPhonesList from './PairedPhonesList.jsx'
import { usePairing } from './use-pairing.js'
import './pairing.css'

export default function PairingSection() {
  const [pairingOpen, setPairingOpen] = useState(false)
  const pendingFocus = useRef(null)
  const scanHeading = useRef(null)
  const consentInput = useRef(null)
  const rosterHeading = useRef(null)
  const hadLive = useRef(false)

  const scheduleFocus = useCallback((target) => {
    pendingFocus.current = target
  }, [])

  const {
    snapshot,
    guests,
    relayOnline,
    live,
    active,
    hasExpiredCode,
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
    allowWorkspace,
    setAllowWorkspace,
    dismissStatus,
    clearInviteError,
    change,
  } = usePairing({ onFocusTarget: scheduleFocus })

  // Close the pairing modal automatically when an active invite finishes or is canceled.
  useEffect(() => {
    const hasLive = Boolean(live)
    if (hadLive.current && !hasLive) {
      setPairingOpen(false)
    }
    hadLive.current = hasLive
  }, [live])

  useEffect(() => {
    if (!pairingOpen || busy || !pendingFocus.current) return
    const target = pendingFocus.current === 'scan' ? scanHeading : consentInput
    pendingFocus.current = null
    target.current?.focus()
  }, [pairingOpen, busy, active])

  const openPairing = useCallback(() => {
    if (!active) {
      setAllowWorkspace(false)
      clearInviteError()
    }
    setPairingOpen(true)
  }, [active, clearInviteError, setAllowWorkspace])

  const inviteError = error && error.action !== 'revoke' ? error.message : null
  const revokeError = error?.action === 'revoke' ? error.message : null

  return (
    <>
      <PairedPhonesList
        guests={guests}
        relayOnline={relayOnline}
        notice={snapshot?.notice}
        listError={listError}
        revokeError={revokeError}
        status={status}
        active={active}
        clock={clock}
        busy={busy}
        revokingId={revokingId}
        justPairedId={justPairedId}
        now={now}
        onRevoke={(id) => change('revoke', id)}
        onOpenPairing={openPairing}
        onDismissStatus={dismissStatus}
        rosterHeadingRef={rosterHeading}
      />

      {pairingOpen && (
        <PairingCard
          active={active}
          hasExpiredCode={hasExpiredCode}
          live={live}
          clock={clock}
          remainingFraction={remainingFraction}
          urgent={urgent}
          relayOnline={relayOnline}
          hasSnapshot={Boolean(snapshot)}
          busy={busy}
          inviteError={inviteError}
          allowWorkspace={allowWorkspace}
          onAllowWorkspaceChange={setAllowWorkspace}
          onStart={() => change('start')}
          onCancel={() => change('cancel')}
          onClose={() => setPairingOpen(false)}
          scanHeadingRef={scanHeading}
          consentInputRef={consentInput}
        />
      )}
    </>
  )
}

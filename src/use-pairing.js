// Desktop pairing lifecycle: polls the daemon's paired-phone roster, tracks
// an active QR invite's countdown, and guards invite creation and revocations.

import { useCallback, useEffect, useRef, useState } from 'react'
import {
  findNewlyPairedPhone,
  pairingApi,
  pairingError,
  remainingLabel,
  remainingRatio,
  remainingSeconds,
} from './pairing.js'
import { createRemovalLock } from './removal-lock.js'

const defaultApi = pairingApi()
const POLL_MS = 3000
const IDLE_CLOCK_MS = 60_000
const URGENT_SECONDS = 30

export function usePairing({ api = defaultApi, onFocusTarget } = {}) {
  const [snapshot, setSnapshot] = useState(null)
  const [live, setLive] = useState(null)
  const [now, setNow] = useState(Date.now)
  const [busy, setBusy] = useState(null)
  const [revokingId, setRevokingId] = useState(null)
  const [error, setError] = useState(null)
  const [listError, setListError] = useState(null)
  const [status, setStatus] = useState(null)
  const [justPairedId, setJustPairedId] = useState(null)
  const [allowWorkspace, setAllowWorkspace] = useState(false)
  const revokeLock = useRef(createRemovalLock())
  const focusRef = useRef(onFocusTarget)
  focusRef.current = onFocusTarget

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
          const joined = findNewlyPairedPhone(live.known, next.phones)
          if (joined) {
            setStatus({ phone: joined.name, phoneId: joined.id })
            setJustPairedId(joined.id)
          } else {
            setStatus({
              message: 'This code is no longer active. Create a new one to connect a phone.',
            })
          }
          setLive(null)
        }
      } catch (err) {
        if (!disposed) setListError(pairingError(err))
        if (!disposed) setStatus(null)
      } finally {
        if (!disposed) timer = setTimeout(read, POLL_MS)
      }
    }
    read()
    return () => {
      disposed = true
      clearTimeout(timer)
    }
  }, [api, busy, live])

  useEffect(() => {
    const interval = live ? 1000 : IDLE_CLOCK_MS
    const tick = setInterval(() => setNow(Date.now()), interval)
    return () => clearInterval(tick)
  }, [live])

  const change = useCallback(
    async (action, id) => {
      if (action === 'revoke' && !revokeLock.current.claim(id)) return
      setBusy(action)
      if (action === 'revoke') setRevokingId(id)
      setError(null)
      setStatus(null)
      try {
        const answer = await api[action](id)
        setSnapshot(answer)
        setListError(null)
        if (action === 'start') {
          const startedAt = Date.now()
          setAllowWorkspace(false)
          setJustPairedId(null)
          focusRef.current?.('scan')
          setNow(startedAt)
          setLive({
            ...answer,
            started_at: startedAt,
            known: new Set(answer.phones.map((phone) => phone.id)),
          })
        } else if (action === 'cancel') {
          focusRef.current?.('consent')
          setLive(null)
          setStatus({ message: 'Pairing code canceled.' })
        } else if (action === 'revoke') {
          setJustPairedId((current) => (current === id ? null : current))
        }
      } catch (err) {
        if (action !== 'revoke' || err?.status !== 404) {
          setError({ action, message: pairingError(err) })
        }
      } finally {
        if (action === 'revoke') {
          revokeLock.current.release()
          setRevokingId(null)
        }
        setBusy(null)
      }
    },
    [api],
  )

  const clock = live ? remainingLabel(live.expires_at, now) : null
  const secondsLeft = live ? remainingSeconds(live.expires_at, now) : 0
  const active = Boolean(live && clock !== 'Expired')
  const remainingFraction = active ? remainingRatio(live, now) : 0
  const urgent = active && secondsLeft > 0 && secondsLeft <= URGENT_SECONDS

  return {
    snapshot,
    guests: snapshot?.phones,
    relayOnline: Boolean(snapshot?.relay_online),
    live,
    active,
    hasExpiredCode: Boolean(live && !active),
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
    dismissStatus: () => setStatus(null),
    clearInviteError: () => setError((current) => (current?.action === 'revoke' ? current : null)),
    change,
  }
}

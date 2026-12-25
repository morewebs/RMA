import { errorCopy } from './error-copy.js'
import { useEffect, useState } from 'react'
import { STALE_NOTE } from './web/poll.js'
import './stale-notice.css'

/// Says over an open chat that it stopped getting updates, and offers to ask
/// again now. It lies over the pane, so nothing under it moves when it comes
/// or goes. `after` is how long the chat may be cut off before it says so.
export default function StaleNotice({ stale: cutOff, after = 0, onRetry }) {
  const [waited, setWaited] = useState(false)
  useEffect(() => {
    setWaited(false)
    if (!cutOff || !after) return undefined
    const timer = setTimeout(() => setWaited(true), after)
    return () => clearTimeout(timer)
  }, [cutOff, after])
  const stale = cutOff && (waited || !after)
  const [asking, setAsking] = useState(false)
  const [why, setWhy] = useState(null)
  const retry = async () => {
    setAsking(true)
    setWhy(null)
    try {
      await onRetry()
    } catch (error) {
      setWhy(errorCopy(error))
    } finally {
      setAsking(false)
    }
  }
  return (
    <div className="stale-notice" data-visible={stale ? 'true' : undefined} role="status" title={stale && why ? why : undefined}>
      {stale && (
        <>
          <span>{STALE_NOTE}</span>
          <button type="button" onClick={retry} disabled={asking}>Try now</button>
        </>
      )}
    </div>
  )
}

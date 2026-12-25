import { errorCopy } from '../error-copy.js'
import { useState } from 'react'
import { STALE_NOTE } from './poll.js'
import './stale-notice.css'

/// Says over an open chat that it stopped getting updates, and offers to ask
/// again now. It lies over the pane, so nothing under it moves when it comes
/// or goes.
export default function StaleNotice({ stale, onRetry }) {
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

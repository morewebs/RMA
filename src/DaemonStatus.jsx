import { useEffect, useState } from 'react'
import LoadingIndicator from './LoadingIndicator.jsx'
import { useConsole } from './state/console.jsx'
import { daemonStatus } from './daemon-status.js'
import { hasTauri, isMobile } from './platform.js'
import workspaceMarkup from './workspace-boot.html?raw'
import { DESKTOP_SLOW_START_MS, startupDelayRemaining } from './startup-timing.js'
import './daemon-status.css'

// How long the button says "Restarting..." after a press. A restart closes
// the old daemon's stdin and waits for it to stop the harnesses it started,
// which is seconds by design; a second press in that window only restarts a
// daemon that is already restarting.
const RETRY_BUSY_MS = 5000

// The screen the app shows while it has no daemon: what happened, when the
// shell has a reason to give, and one button that starts it again. It is
// not a dead end: the console keeps asking, so the panel leaves by itself
// the moment a daemon answers. `onManualConnect` keeps the door open for
// someone who runs the daemon themselves instead of the app's sidecar, and
// only on a computer: the phone app has no daemon of its own to point at,
// so an address form there would ask for something a phone cannot produce.
export default function DaemonStatus({ onManualConnect = null }) {
  const { daemon, connection, retryDaemon } = useConsole()
  const status = daemonStatus(daemon)
  // The console reaches this screen two ways: the shell said something is
  // wrong, or the boot grace ran out with the daemon still starting. Only the
  // first is a failure to restart - on a boot that is merely slow the button
  // would throw a healthy start away, so it waits for the shell's own reason.
  const booting = connection?.grace === true && !daemon?.error
  const failed = status.tone === 'failed' || connection?.state === 'error'
  const [retrying, setRetrying] = useState(false)
  const [showSkeleton, setShowSkeleton] = useState(() => startupDelayRemaining() === 0)
  useEffect(() => {
    if (showSkeleton || failed) return undefined
    const timer = setTimeout(() => setShowSkeleton(true), startupDelayRemaining())
    return () => clearTimeout(timer)
  }, [failed, showSkeleton])

  // Reload and manual connect wait until the start is slow: offered at once,
  // they read as if something had already gone wrong.
  const [slow, setSlow] = useState(() => startupDelayRemaining(undefined, DESKTOP_SLOW_START_MS) === 0)
  useEffect(() => {
    if (slow) return undefined
    const timer = setTimeout(() => setSlow(true), startupDelayRemaining(undefined, DESKTOP_SLOW_START_MS))
    return () => clearTimeout(timer)
  }, [slow])

  // A press is the only acknowledgement a person gets: the panel keeps the
  // same words while the shell works, and without this the button would take
  // another press and start a second restart on top of the first.
  useEffect(() => {
    if (!retrying) return undefined
    const timer = setTimeout(() => setRetrying(false), RETRY_BUSY_MS)
    return () => clearTimeout(timer)
  }, [retrying])

  // The button restarts the shell's sidecar. A browser tab has no shell and
  // no daemon to restart, so the offer is left out there rather than pressed
  // into nothing.
  const canRetry = status.action === 'try-now' && !booting && failed && hasTauri

  const retryNow = () => {
    if (retrying) return
    setRetrying(true)
    retryDaemon()
  }

  if (showSkeleton && !failed) {
    return (
      <div className="startup-native">
        <div className="startup-native-layout" aria-hidden="true" dangerouslySetInnerHTML={{ __html: workspaceMarkup }} />
        <div className="startup-native-status">
          <p className="startup-note" role="status">
            <span className="startup-live-dot" aria-hidden="true" />
            {status.title}
          </p>
          {/* Always laid out, so showing it moves nothing above. */}
          <div className="startup-native-actions" data-visible={slow || undefined}>
            <button type="button" onClick={() => window.location.reload()}>Reload RMA</button>
            {onManualConnect && !isMobile && <button type="button" onClick={onManualConnect}>Connect by address instead</button>}
          </div>
        </div>
      </div>
    )
  }

  return (
    <div className="ds">
      <div className="ds-panel" data-pending={!failed || undefined}>
        {failed ? (
          <div className="ds-diagnostic" role="status">
            <h1 className="ds-title">{status.tone === 'failed' ? status.title : 'Could not connect to the background service'}</h1>
            {(status.detail || connection?.error) && (
              <p className="ds-detail pv">{status.detail || connection.error}</p>
            )}
            {status.tone === 'failed' && <p className="ds-note">{status.note}</p>}
          </div>
        ) : <LoadingIndicator label={status.title} size="large" />}
        {canRetry && (
          <button className="ds-cta" onClick={retryNow} disabled={retrying}>
            {retrying ? 'Restarting...' : 'Try now'}
          </button>
        )}
        {/* With no restart to offer, a reload is the failure's one recovery,
            so it takes the button's place instead of a link's. */}
        <button type="button" className={failed && !canRetry ? 'ds-cta ds-reload' : 'ds-link ds-reload'}
          onClick={() => window.location.reload()}>
          Reload RMA
        </button>
        {onManualConnect && !isMobile && (
          <button className="ds-link" onClick={onManualConnect}>
            Connect by address instead
          </button>
        )}
      </div>
    </div>
  )
}

import { useState } from 'react'
import { SplashMark } from '../Splash.jsx'
import './loading.css'

export default function WebLoadingScreen({
  state,
  paired = false,
  onRetry = null,
  onOpenDevices = null,
  onContinue = null,
  onSignOut = null,
}) {
  const [retrying, setRetrying] = useState(false)
  if (!state?.screen) return null

  const handleRetry = async () => {
    if (!onRetry || retrying) return
    setRetrying(true)
    try {
      await onRetry()
    } finally {
      setRetrying(false)
    }
  }

  const {
    tone,
    deviceScoped,
    machineName,
    heading,
    slowNote,
    detail,
    slow,
    canContinue,
  } = state

  if (tone === 'error') {
    const showMachineInHeading = Boolean(deviceScoped && machineName)
    return (
      <main className="web-boot" role="alert">
        <section className="web-boot-panel">
          <div className="web-boot-panel-brand">
            <SplashMark className="web-boot-panel-mark" />
            <span>RMA</span>
          </div>
          <h1 className="web-boot-error-title">
            {showMachineInHeading ? (
              <>
                {heading} <span className="pv">{machineName}</span>
              </>
            ) : (
              heading
            )}
          </h1>
          {detail && <p className="web-boot-error-detail">{detail}</p>}
          <div className="web-boot-error-actions">
            {onRetry && (
              <button
                type="button"
                className="web-boot-btn web-boot-btn--primary"
                onClick={handleRetry}
                disabled={retrying}
              >
                {retrying ? 'Connecting...' : 'Try again'}
              </button>
            )}
            {!paired && deviceScoped && onOpenDevices && (
              <button
                type="button"
                className="web-boot-btn"
                onClick={onOpenDevices}
              >
                Open Devices
              </button>
            )}
            {paired && onSignOut && (
              <button
                type="button"
                className="web-boot-btn"
                onClick={onSignOut}
              >
                Forget this pairing
              </button>
            )}
          </div>
          <div className="web-boot-links web-boot-links--left">
            <button
              type="button"
              className="web-boot-link"
              onClick={() => window.location.reload()}
            >
              Reload RMA
            </button>
            {!paired && onSignOut && (
              <button
                type="button"
                className="web-boot-link"
                onClick={onSignOut}
              >
                Sign out
              </button>
            )}
          </div>
        </section>
      </main>
    )
  }

  return (
    <main className="web-boot" aria-busy="true">
      <div className="web-boot-stage" role="status" aria-live="polite">
        <div className="web-boot-mark-wrap" aria-hidden="true">
          <SplashMark className="web-boot-mark" />
        </div>
        <div className="web-boot-heading">
          <svg className="web-boot-spinner" viewBox="0 0 16 16" aria-hidden="true">
            <circle className="web-boot-spinner-track" cx="8" cy="8" r="6" />
            <circle className="web-boot-spinner-arc" cx="8" cy="8" r="6" />
          </svg>
          <h1 className="web-boot-title">
            {deviceScoped && machineName ? (
              <>
                {heading} <span className="pv">{machineName}</span>
              </>
            ) : (
              heading
            )}
          </h1>
        </div>
        <div
          className="web-boot-slow"
          data-visible={slow ? 'true' : 'false'}
          aria-hidden={!slow || undefined}
          inert={!slow || undefined}
        >
          <p className="web-boot-slow-note">{slowNote}</p>
          <div className="web-boot-links">
            {canContinue && onContinue && (
              <button
                type="button"
                className="web-boot-link web-boot-link--strong"
                onClick={onContinue}
              >
                Open workspace
              </button>
            )}
            {!paired && deviceScoped && onOpenDevices && (
              <button
                type="button"
                className="web-boot-link"
                onClick={onOpenDevices}
              >
                Open Devices
              </button>
            )}
            <button
              type="button"
              className="web-boot-link"
              onClick={() => window.location.reload()}
            >
              Reload RMA
            </button>
          </div>
        </div>
      </div>
    </main>
  )
}

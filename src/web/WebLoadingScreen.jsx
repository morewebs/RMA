import { useLayoutEffect, useState } from 'react'
import { createPortal } from 'react-dom'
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
  const recovery = document.getElementById('ui-recovery')
  const slot = recovery?.querySelector('[data-startup-status]')
  const keepWorkspaceVisible = Boolean(slot && state?.screen && state.tone !== 'error')
  useLayoutEffect(() => {
    if (!keepWorkspaceVisible) return undefined
    recovery.dataset.workspacePending = ''
    return () => { delete recovery.dataset.workspacePending }
  }, [keepWorkspaceVisible, recovery])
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

  const progress = (
    <>
      <p className="startup-note" role="status">
        <span className="startup-live-dot" aria-hidden="true" />
        <span className="web-boot-title">
          {deviceScoped && machineName ? <>{heading} <span className="pv">{machineName}</span></> : heading}
        </span>
      </p>
      <div className="startup-action-row" data-visible={slow ? 'true' : 'false'} hidden={!slow}>
        {canContinue && onContinue && (
          <button type="button" className="web-boot-link web-boot-link--strong" onClick={onContinue}>Open workspace</button>
        )}
        {!paired && deviceScoped && onOpenDevices && (
          <button type="button" className="web-boot-link" onClick={onOpenDevices}>Open Devices</button>
        )}
        <button type="button" className="web-boot-link" onClick={() => window.location.reload()}>Reload RMA</button>
      </div>
    </>
  )
  return slot ? createPortal(progress, slot) : <div className="startup-notice">{progress}</div>
}

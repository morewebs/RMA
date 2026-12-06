// Stitch-ready Web Push settings card for the web console. Lets a user turn
// encrypted push notifications on or off, sends an optional encrypted test
// envelope, and guides iOS Safari users through "Add to Home Screen".

import { useState } from 'react'
import Toggle from '../Toggle.jsx'
import { errorCopy } from '../error-copy.js'
import {
  detectPushSupport,
  subscribeWebPush,
  unsubscribeWebPush,
} from './pwa.js'
import '../panels.css'
import './web-shell.css'

export default function WebPushSection({
  vapidPublicKey = '',
  deviceLabel = '',
  initialEnabled = false,
  swUrl = './sw.js',
  onSubscribe,
  onUnsubscribe,
  onSendTest,
}) {
  const [support, setSupport] = useState(() => detectPushSupport())
  const [enabled, setEnabled] = useState(Boolean(initialEnabled))
  const [busy, setBusy] = useState(false)
  const [statusNote, setStatusNote] = useState('')
  const [errorText, setErrorText] = useState('')

  const handleToggle = async () => {
    if (busy) return
    setBusy(true)
    setErrorText('')
    setStatusNote('')
    try {
      if (!enabled) {
        const sub = await subscribeWebPush({
          vapidPublicKey,
          swUrl,
          label: deviceLabel,
          onRegister: onSubscribe,
        })
        setEnabled(true)
        setSupport(detectPushSupport())
        setStatusNote(
          sub?.endpoint
            ? 'Encrypted push notifications are active on this device.'
            : 'Push notifications are active.',
        )
      } else {
        await unsubscribeWebPush({
          swUrl,
          onUnregister: onUnsubscribe,
        })
        setEnabled(false)
        setSupport(detectPushSupport())
        setStatusNote('Push notifications are turned off on this device.')
      }
    } catch (err) {
      setSupport(detectPushSupport())
      setErrorText(errorCopy(err))
    } finally {
      setBusy(false)
    }
  }

  const handleTest = async () => {
    if (busy || typeof onSendTest !== 'function') return
    setBusy(true)
    setErrorText('')
    setStatusNote('')
    try {
      await onSendTest()
      setStatusNote('Encrypted test alert prepared. No plaintext leaves your machine.')
    } catch (err) {
      setErrorText(errorCopy(err))
    } finally {
      setBusy(false)
    }
  }

  const toggleDisabled = busy || (!enabled && !support.supported)

  return (
    <section aria-labelledby="web-push-heading">
      <h2 id="web-push-heading" className="pn-section">Notifications</h2>
      <div className="pn-list pn-list--tight">
        <div className="pn-row">
          <div>
            <div className="pn-name">Push notifications</div>
            <div className="pn-detail">
              Encrypted alerts for App approvals, questions, failed automations, and runs over 15s.
              Prompt and code text stay encrypted on your devices.
            </div>
          </div>
          <Toggle
            checked={enabled}
            onChange={handleToggle}
            disabled={toggleDisabled}
            label="Push notifications"
            title={support.reason || 'Turn encrypted push notifications on or off'}
          />
        </div>
      </div>

      {support.iosInstallRequired && (
        <div className="web-push-card" role="note">
          <p className="web-push-card-title">Install on iOS to enable push alerts</p>
          <ol className="web-push-steps">
            <li>Tap the Safari Share button at the bottom of the screen.</li>
            <li>Choose Add to Home Screen, then tap Add.</li>
            <li>Open OpenRemote from your Home Screen icon and switch Push notifications on here.</li>
          </ol>
        </div>
      )}

      {!support.iosInstallRequired && support.reason && !enabled && (
        <div className="web-push-card" role="note">
          {support.reason}
        </div>
      )}

      {enabled && typeof onSendTest === 'function' && (
        <div className="web-push-actions">
          <button
            type="button"
            className="web-push-btn"
            disabled={busy}
            onClick={handleTest}
          >
            Send encrypted test
          </button>
        </div>
      )}

      {statusNote && (
        <p className="web-push-status" role="status">
          {statusNote}
        </p>
      )}

      {errorText && (
        <p className="web-push-error" role="alert">
          {errorText}
        </p>
      )}
    </section>
  )
}

import { useEffect, useRef, useState } from 'react'
import { SplashMark } from '../Splash.jsx'
import LoadingStatus from './LoadingStatus.jsx'
import WebShell from './WebShell.jsx'
import { createPairedLink } from './paired-link.js'
import './web-signin.css'

export default function PairedEntry({ pairing }) {
  const [link] = useState(() => createPairedLink(pairing.room,
    import.meta.env.DEV && import.meta.env.VITE_OPENREMOTE_PAIRING_FIXTURE === 'true'
      ? { api: '/app/__pairing-fixture' } : undefined))
  const [machine, setMachine] = useState(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState(null)
  const [invite, setInvite] = useState(pairing.invite)
  const started = useRef(false)

  async function connect() {
    setBusy(true)
    setError(null)
    try {
      setMachine(await link.connect(invite, 'Phone browser'))
      setInvite(null)
    } catch (err) {
      setError(err.message)
    } finally {
      setBusy(false)
    }
  }
  useEffect(() => {
    if (started.current || pairing.invite || !link.saved) return
    started.current = true
    void connect()
  }, [])

  if (machine) {
    return <WebShell machine={machine} peer={link} paired onSignOut={() => {
      link.forget()
      setMachine(null)
    }} />
  }
  const canConnect = Boolean(invite || link.saved)
  return (
    <div className="web-signin is-door">
      <div className="web-signin-content">
        <main className="web-signin-main web-signin-panel">
          <div className="web-signin-door-wrap">
            <div className="web-signin-brand is-centered">
              <SplashMark className="web-signin-mark" />
              <span>OpenRemote</span>
            </div>
            <section className="web-signin-door">
              <h1>Connect to OpenRemote</h1>
              <p>{canConnect
                ? 'Open this computer’s chats and Apps on your phone. No account needed.'
                : 'Open Mobile in OpenRemote on your computer and scan a pairing code.'}</p>
              {error && <p className="web-signin-problem" role="alert">{error}</p>}
              {busy ? <LoadingStatus>Connecting to your computer...</LoadingStatus> : canConnect && (
                <button type="button" className="web-signin-primary" onClick={connect}>{error ? 'Try again' : 'Connect phone'}</button>
              )}
            </section>
          </div>
        </main>
      </div>
    </div>
  )
}

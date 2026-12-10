import { Suspense, useEffect, useRef, useState } from 'react'
import { SplashMark } from '../Splash.jsx'
import WebShell, { preloadWebShell } from './LazyWebShell.jsx'
import WebLoadingScreen from './WebLoadingScreen.jsx'
import { resolveWebBootState, SLOW_BOOT_MS } from './boot-state.js'
import { createPairedLink } from './paired-link.js'
import './web-signin.css'

export default function PairedEntry({ pairing }) {
  const [link] = useState(() => createPairedLink(pairing.room,
    import.meta.env.DEV && import.meta.env.VITE_OPENREMOTE_PAIRING_FIXTURE === 'true'
      ? { api: '/app/__pairing-fixture' } : undefined))
  const [machine, setMachine] = useState(null)
  const [busy, setBusy] = useState(false)
  const [slow, setSlow] = useState(false)
  useEffect(() => {
    if (!busy) return undefined
    const timer = setTimeout(() => setSlow(true), SLOW_BOOT_MS)
    return () => clearTimeout(timer)
  }, [busy])
  const [error, setError] = useState(null)
  const [invite, setInvite] = useState(pairing.invite)
  const started = useRef(false)

  async function connect() {
    setBusy(true)
    setSlow(false)
    setError(null)
    preloadWebShell()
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
    const forget = () => {
      link.forget()
      setMachine(null)
    }
    const loading = resolveWebBootState({ phase: 'booting', paired: true, machineName: machine.name })
    return (
      <Suspense fallback={<WebLoadingScreen state={loading} paired onSignOut={forget} />}>
        <WebShell machine={machine} peer={link} paired onSignOut={forget} />
      </Suspense>
    )
  }
  if (busy) return <WebLoadingScreen state={resolveWebBootState({ phase: 'booting', paired: true, slow })} paired />
  const canConnect = Boolean(invite || link.saved)
  return (
    <div className="web-signin is-door">
      <div className="web-signin-content">
        <main className="web-signin-main web-signin-panel">
          <div className="web-signin-door-wrap">
            <div className="web-signin-brand is-centered">
              <SplashMark className="web-signin-mark" />
              <span>RMA</span>
            </div>
            <section className="web-signin-door">
              <h1>Connect to RMA</h1>
              <p>{canConnect
                ? 'Open this computer’s chats and Apps on your phone. No account needed.'
                : 'Open Mobile in RMA on your computer and scan a pairing code.'}</p>
              {error && <p className="web-signin-problem" role="alert">{error}</p>}
              {canConnect && (
                <button type="button" className="web-signin-primary" onClick={connect}>{error ? 'Try again' : 'Connect phone'}</button>
              )}
            </section>
          </div>
        </main>
      </div>
    </div>
  )
}

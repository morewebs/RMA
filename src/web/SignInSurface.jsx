// Sign in, then hand the account directly to the workspace.
import { useEffect, useRef, useState } from 'react'
import { LockKey, WarningCircle } from '@phosphor-icons/react'
import { SplashMark } from '../Splash.jsx'
import { APP_REDIRECT, authorizeUrl, challengeFor, otherAccountUrl, redirectFor, stateFor, tokenBody, tokenUrl, verifierFor } from './cloud.js'
import LoadingStatus from './LoadingStatus.jsx'
import { clearPending, loadPending, loadTokens, markSignInSeen, savePending, saveTokens, signInSeen } from './session.js'
import { assertDashboardAccount, dashboardPopup } from './dashboard-embed.js'
import { workspaceRoute, workspaceSearch } from './workspace-route.js'
import './web-signin.css'
import './web-entry.css'

export default function SignInSurface({ target, embeddedAccount, onReady }) {
  const [problem, setProblem] = useState(null)
  const [checking, setChecking] = useState(() => new URLSearchParams(location.search).has('code'))
  const redirect = redirectFor(window.location)
  // Arriving at rma.sh signed out opens the account page without a stop here.
  const [direct, setDirect] = useState(() => !embeddedAccount && redirect === APP_REDIRECT && !signInSeen() &&
    !['code', 'error'].some((key) => new URLSearchParams(location.search).has(key)))
  const [starting, setStarting] = useState(false)
  const started = useRef(false)
  const busy = useRef(false)
  const popupRef = useRef(null)

  const finish = useRef(null)
  finish.current = async (params, topLevel) => {
    const state = params.get('state')
    const code = params.get('code')
    const pending = loadPending(state)
    if (state) clearPending(state)
    const destination = pending?.destination || location.search
    const next = workspaceRoute(destination)
    const gateway = pending?.api && pending?.issuer && !embeddedAccount
      ? { api: pending.api, issuer: pending.issuer } : target
    if (topLevel) history.replaceState(history.state, '', location.pathname + workspaceSearch(destination, next))
    if (params.has('error')) throw new Error(params.get('error_description') || 'Sign-in was cancelled.')
    if (!code || !pending) {
      if (loadTokens()) { onReady(gateway, next); return }
      throw new Error('This sign-in did not start in this browser. Sign in again.')
    }
    const response = await fetch(tokenUrl(gateway.issuer), {
      method: 'POST',
      headers: { 'Content-Type': 'application/x-www-form-urlencoded' },
      body: tokenBody({ code, redirect: pending.redirect || redirect, verifier: pending.verifier }),
      signal: AbortSignal.timeout(15000),
    })
    const payload = await response.json().catch(() => null)
    if (!response.ok || typeof payload?.access_token !== 'string' || !payload.access_token) {
      throw new Error(payload?.error_description || 'Could not finish sign-in. Try again.')
    }
    await assertDashboardAccount(embeddedAccount, gateway.issuer, payload.access_token)
    if (!saveTokens({
      access: payload.access_token,
      refresh: typeof payload.refresh_token === 'string' ? payload.refresh_token : null,
      expiresAt: Number.isFinite(payload.expires_in) ? Date.now() + payload.expires_in * 1000 : 0,
    })) throw new Error('Allow browser storage for RMA, then sign in again.')
    onReady(gateway, next)
  }

  useEffect(() => {
    if (started.current) return
    started.current = true
    const params = new URLSearchParams(location.search)
    const kept = markSignInSeen()
    if (direct && kept) { void signIn(); return }
    setDirect(false)
    if (!params.has('code') && !params.has('error')) return
    void finish.current(params, true)
      .catch((error) => setProblem(error.message || 'Could not finish sign-in.'))
      .finally(() => setChecking(false))
  }, [])
  useEffect(() => () => popupRef.current?.close(), [])
  // Back from the account page can restore this one exactly as it was left.
  useEffect(() => {
    const restore = (event) => {
      if (!event.persisted) return
      busy.current = false
      setStarting(false)
      setDirect(false)
    }
    window.addEventListener('pageshow', restore)
    return () => window.removeEventListener('pageshow', restore)
  }, [])

  const signIn = async (another = false) => {
    if (busy.current) return
    busy.current = true
    setStarting(true)
    setProblem(null)
    let popup
    let state
    let navigating = false
    try {
      const verifier = verifierFor()
      state = stateFor()
      if (embeddedAccount) popup = popupRef.current = dashboardPopup(state)
      const challenge = await challengeFor(verifier)
      const saved = savePending({ verifier, state, redirect, api: target.api, issuer: target.issuer,
        destination: workspaceSearch(location.search, workspaceRoute(location.search)),
      })
      if (!saved) throw new Error('Allow browser storage for RMA, then sign in again.')
      const url = authorizeUrl({ issuer: target.issuer, redirect, state, challenge })
      if (popup) await finish.current(await popup.authorize(url), false)
      else { location.assign(another ? otherAccountUrl(target.issuer, url) : url); navigating = true }
    } catch (error) {
      popup?.close()
      if (state) clearPending(state)
      if (error.name !== 'AbortError') setProblem(error.message || 'Could not start sign-in.')
    } finally {
      popupRef.current = null
      if (!navigating) { busy.current = false; setStarting(false); setDirect(false) }
    }
  }

  const actionLabel = checking ? 'Finishing sign-in...' : starting ? 'Opening sign-in...' : embeddedAccount ? 'Continue with moreweb' : 'Sign in'
  const recovery = problem && <p className="web-signin-problem is-door" role="alert"><WarningCircle size={17} aria-hidden="true" /><span>{problem}</span></p>

  if (!embeddedAccount) {
    return (
      <main className="rma-entry">
        <header className="rma-entry-header">
          <a href="https://rma.sh/" className="rma-entry-brand" aria-label="RMA home">
            <SplashMark className="web-signin-mark" /><span>rma<span>.sh</span></span>
          </a>
          <a href="https://rma.sh/guides" className="rma-entry-link">Guides</a>
        </header>
        {direct || checking ? <p className="rma-entry-status" role="status">{checking ? 'Finishing sign-in...' : 'Opening sign-in...'}</p>
          : <section className="rma-entry-panel" aria-labelledby="web-signin-heading">
            <h1 id="web-signin-heading">Sign in to RMA</h1>
            <p>Start a chat or pick up where you left off on a computer running RMA.</p>
            {recovery}
            <button type="button" className="web-signin-primary" onClick={() => signIn()} disabled={starting}>{actionLabel}</button>
            <button type="button" className="rma-entry-other" onClick={() => signIn(true)} disabled={starting}>Use a different account</button>
            <p className="rma-entry-new">No computer running RMA yet? <a href="https://rma.sh/#download">Get RMA</a></p>
          </section>}
      </main>
    )
  }

  return (
    <main className="web-signin is-door rma-signin">
      <section className="web-signin-panel" aria-labelledby="web-signin-heading">
        <div className="web-signin-door-wrap">
          <div className="web-signin-brand is-centered"><SplashMark className="web-signin-mark" /><span>RMA</span></div>
          <div className="web-signin-door">
            <h1 id="web-signin-heading">Connect RMA</h1>
            {checking ? <LoadingStatus>Finishing sign-in...</LoadingStatus> : <>
              <p>Pick up your chats from any linked computer.</p>
              <button type="button" className="web-signin-primary" onClick={() => signIn()} disabled={starting}>
                {actionLabel}
              </button>
              <p className="web-signin-door-note"><LockKey size={14} aria-hidden="true" />Your chats and files stay on your computers.</p>
            </>}
            <div className="web-signin-recovery">
              {starting && <button type="button" className="web-signin-cancel" onClick={() => popupRef.current?.close()}>Cancel sign-in</button>}
              {recovery}
            </div>
          </div>
        </div>
      </section>
    </main>
  )
}

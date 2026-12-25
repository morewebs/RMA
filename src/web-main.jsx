// The web console's entry: sign in, and enter the desktop console's Cloud
// mode. The browser has no daemon and no harnesses; it is a device of the
// account, and every chat runs on a machine the person picked.
//
// The desktop entry is unchanged: there the shell starts the daemon and
// reports its address. Here the page reaches the user's own machines the way
// another device would: through the account's relay, asking only what a peer
// may ask a machine for.

import { StrictMode, Suspense, useEffect, useRef, useState } from 'react'
import { createRoot } from 'react-dom/client'
import '@fontsource/inter/400.css'
import '@fontsource/inter/500.css'
import '@fontsource/inter/600.css'
import '@fontsource/geist-mono/400.css'
import './base.css'
import './privacy.css'
import WebLoadingScreen from './web/WebLoadingScreen.jsx'
import { resolveWebBootState, SLOW_BOOT_MS } from './web/boot-state.js'
import { restoreBootPrefs, watchAppearance } from './settings.js'
import { openLinksOutside } from './platform.js'
import { loadPeer, browserDeviceName } from './web/peer.js'
import { cloudTarget, isConsoleOrigin, PRODUCTION, signOutUrl } from './web/cloud.js'
import { accountTokens, verifySignIn } from './web/account-session.js'
import { clearDevice, clearTokens, configureDashboardSession, leaveForSignOut, loadTokens, onSignedOut } from './web/session.js'
import WebShell, { preloadWebShell } from './web/LazyWebShell.jsx'
import SignInSurface from './web/SignInSurface.jsx'
import PairedEntry from './web/PairedEntry.jsx'
import { pairingRoute } from './web/paired-link.js'
import RootBoundary from './RootBoundary.jsx'
import { bootLanguage } from './i18n/boot.js'
import { LanguageProvider } from './i18n/react.jsx'
import { installSoundUnlock } from './features/sounds/sounds.js'
import { dashboardContext, relayPopupCallback } from './web/dashboard-embed.js'
import { configureIdentityScope } from './peer/identity.js'
import { registerServiceWorker } from './web/pwa.js'
import { workspaceRoute, workspaceSearch } from './web/workspace-route.js'
import { afterBackLayers } from './use-back.js'

// Before first paint: the persisted reduce-motion, density and privacy mode,
// so the page never flashes animated, mis-spaced or readable.
restoreBootPrefs(document, window.location)
watchAppearance(document)
openLinksOutside(document)
// Sound cues may only start after a gesture.
installSoundUnlock()
function WebRoot({ embeddedAccount, dashboard }) {
  const [route, setRoute] = useState(() => {
    const query = new URLSearchParams(location.search)
    return { step: query.has('code') || query.has('error') ? 'signin' : 'booting' }
  })
  const [workspace, setWorkspace] = useState(() => workspaceRoute(location.search))
  const navigating = useRef(false)
  const [slowBoot, setSlowBoot] = useState(false)
  const [restoreAttempt, setRestoreAttempt] = useState(0)
  const [peer, setPeer] = useState(null)
  const [tokens, setTokens] = useState(null)
  const openingWorkspace = route.step === 'booting' || route.step === 'shell'
  const [target, setTarget] = useState(() => embeddedAccount ? PRODUCTION : cloudTarget({
    search: window.location.search,
    env: window.__OPENREMOTE_CLOUD__,
    hostname: window.location.hostname,
  }))

  useEffect(() => {
    const onPop = () => { if (!navigating.current) setWorkspace(workspaceRoute(location.search)) }
    window.addEventListener('popstate', onPop)
    return () => window.removeEventListener('popstate', onPop)
  }, [])

  const navigate = (next) => {
    const search = workspaceSearch(location.search, next)
    navigating.current = true
    setWorkspace(next)
    afterBackLayers(() => {
      if (search !== location.search) history.pushState({}, '', location.pathname + search)
      navigating.current = false
    })
  }

  useEffect(() => {
    if (!openingWorkspace) {
      setSlowBoot(false)
      return undefined
    }
    const timer = setTimeout(() => setSlowBoot(true), SLOW_BOOT_MS)
    return () => clearTimeout(timer)
  }, [openingWorkspace, restoreAttempt])

  useEffect(() => {
    if (route.step !== 'booting') return undefined
    let cancelled = false
    ;(async () => {
      const link = await loadPeer()
      if (cancelled) return
      setPeer(link)
      let savedTokens = loadTokens()
      if (!savedTokens) {
        setRoute({ step: 'signin' })
        return
      }
      preloadWebShell()
      try {
        if (!link) throw new Error('This browser could not load the RMA connection.')
        savedTokens = await accountTokens(target)
        await link.ensureDevice({
          api: target.api,
          accessToken: savedTokens.access,
          name: browserDeviceName(),
        })
      } catch (error) {
        const ended = error?.code === 'session_expired' || !await verifySignIn(target)
        if (!cancelled) setRoute({ step: ended ? 'signin' : 'restore-error' })
        return
      }
      if (!cancelled) {
        setTokens(savedTokens)
        setRoute({ step: 'shell', restored: true })
      }
    })()
    return () => {
      cancelled = true
    }
  }, [route.step, target, restoreAttempt])

  // moreweb's sign-in covers all of its products in this browser, so it can
  // end from any of them. Coming back to this page is when that shows.
  const signedIn = route.step === 'shell' || route.step === 'restore-error'
  useEffect(() => {
    if (!signedIn) return undefined
    const onEnd = () => {
      peer?.close?.()
      setTokens(null)
      setRoute({ step: 'signin' })
    }
    const onVisible = () => { if (document.visibilityState === 'visible') void verifySignIn(target) }
    const stop = onSignedOut(onEnd)
    document.addEventListener('visibilitychange', onVisible)
    return () => {
      stop()
      document.removeEventListener('visibilitychange', onVisible)
    }
  }, [signedIn, peer, target])

  // Back from moreweb's sign-out page can restore this one as it was left.
  useEffect(() => {
    if (route.step !== 'leaving') return undefined
    const restore = (event) => { if (event.persisted) location.reload() }
    window.addEventListener('pageshow', restore)
    return () => window.removeEventListener('pageshow', restore)
  }, [route.step])

  const signOut = () => {
    peer?.close?.()
    setTokens(null)
    if (!embeddedAccount && isConsoleOrigin(location.origin)) {
      leaveForSignOut()
      setRoute({ step: 'leaving' })
      location.assign(signOutUrl(target.issuer))
      return
    }
    clearDevice()
    clearTokens()
    setRoute({ step: 'signin' })
  }

  if (route.step === 'shell' && peer && tokens) {
    const loading = resolveWebBootState({
      phase: 'booting', slow: slowBoot,
    })
    return (
      <StrictMode>
        <Suspense fallback={<WebLoadingScreen state={loading} onSignOut={signOut} />}>
          <WebShell
            deviceScope={workspace.device ?? dashboard?.machine ?? null}
            initialView={workspace.view}
            initialTeam={workspace.team}
            onWorkspaceChange={embeddedAccount ? null : navigate}
            bootDraftEnabled={route.restored && !embeddedAccount && !workspace.view && !workspace.device}
            peer={peer}
            tokens={tokens}
            target={target}
            onSignOut={signOut}
            composerScope={embeddedAccount ? `dashboard:${embeddedAccount}` : null}
          />
        </Suspense>
      </StrictMode>
    )
  }
  if (route.step === 'restore-error') {
    return <WebLoadingScreen
      state={{ screen: true, tone: 'error', heading: 'Could not open your workspace', detail: 'Check your connection and try again. Your sign-in is still saved.' }}
      onRetry={() => {
        setSlowBoot(false)
        setRoute({ step: 'booting' })
        setRestoreAttempt((attempt) => attempt + 1)
      }}
      onSignOut={signOut}
    />
  }

  const bootState =
    route.step === 'booting'
      ? resolveWebBootState({
          phase: 'booting',
          slow: slowBoot,
        })
      : null

  return (
    <StrictMode>
      {bootState && <WebLoadingScreen state={bootState} onSignOut={signOut} />}
      {route.step === 'leaving' && <main className="rma-entry"><p className="rma-entry-status" role="status">Opening moreweb...</p></main>}
      {route.step === 'signin' && <SignInSurface target={target} embeddedAccount={embeddedAccount} onReady={(gateway, next) => {
        setTarget(gateway)
        setWorkspace(next)
        setRoute({ step: 'booting' })
      }} />}
    </StrictMode>
  )
}

async function boot() {
  if (relayPopupCallback()) return
  // A language that will not load must not keep the page blank.
  await bootLanguage().catch(() => {})
  const root = createRoot(document.getElementById('root'))
  try {
    const dashboard = await dashboardContext()
    const embeddedAccount = dashboard?.account ?? null
    configureDashboardSession(embeddedAccount)
    configureIdentityScope(embeddedAccount)
    const pairing = !embeddedAccount && pairingRoute(window.location, window.history)
    if (!embeddedAccount && typeof navigator !== 'undefined' && 'serviceWorker' in navigator) {
      registerServiceWorker().catch(() => {})
    }
    root.render(
      <RootBoundary>
        <LanguageProvider>
          {() => (pairing ? <PairedEntry pairing={pairing} /> : <WebRoot embeddedAccount={embeddedAccount} dashboard={dashboard} />)}
        </LanguageProvider>
      </RootBoundary>,
    )
  } catch {
    root.render(<main role="alert" className="web-embed-error">Open the console from your Moreweb Dashboard to continue.</main>)
  }
}

boot()

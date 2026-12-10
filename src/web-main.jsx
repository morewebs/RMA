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
import { restoreBootPrefs } from './settings.js'
import { openLinksOutside } from './platform.js'
import { loadPeer, browserDeviceName } from './web/peer.js'
import { cloudTarget, PRODUCTION } from './web/cloud.js'
import { accountTokens } from './web/account-session.js'
import { clearDevice, clearTokens, configureDashboardSession, loadDevice, loadTokens, saveDevice } from './web/session.js'
import WebShell, { preloadWebShell } from './web/LazyWebShell.jsx'
import SignInSurface from './web/SignInSurface.jsx'
import PairedEntry from './web/PairedEntry.jsx'
import { pairingRoute } from './web/paired-link.js'
import RootBoundary from './RootBoundary.jsx'
import { dashboardContext, relayPopupCallback } from './web/dashboard-embed.js'
import { configureIdentityScope } from './peer/identity.js'
import { registerServiceWorker } from './web/pwa.js'

// Before first paint: the persisted reduce-motion, density and privacy mode,
// so the page never flashes animated, mis-spaced or readable.
restoreBootPrefs(document, window.location)
openLinksOutside(document)
function WebRoot({ embeddedAccount, dashboard }) {
  const [route, setRoute] = useState({ step: 'booting' })
  const [slowBoot, setSlowBoot] = useState(false)
  const [restoreAttempt, setRestoreAttempt] = useState(0)
  const [peer, setPeer] = useState(null)
  const [tokens, setTokens] = useState(null)
  const sessionEpoch = useRef(0)
  const openingWorkspace = route.step === 'booting' || route.step === 'shell'
  const target = embeddedAccount ? PRODUCTION : cloudTarget({
    search: window.location.search,
    env: window.__OPENREMOTE_CLOUD__,
  })

  useEffect(() => {
    if (!openingWorkspace) {
      setSlowBoot(false)
      return undefined
    }
    const timer = setTimeout(() => setSlowBoot(true), SLOW_BOOT_MS)
    return () => clearTimeout(timer)
  }, [openingWorkspace, restoreAttempt])

  // A machine picked on an earlier visit is worth exactly as much as the link
  // that carried it: without the link, or without the account tokens that got
  // this page that far, the front door is the honest place to stand again.
  useEffect(() => {
    let cancelled = false
    ;(async () => {
      const link = await loadPeer()
      if (cancelled) return
      setPeer(link)
      const saved = loadDevice()
      let savedTokens = loadTokens()
      if (dashboard?.machine || !link || !saved || !savedTokens) {
        setRoute({ step: 'signin' })
        return
      }
      preloadWebShell()
      try {
        savedTokens = await accountTokens(target)
        await link.ensureDevice({
          api: target.api,
          accessToken: savedTokens.access,
          name: browserDeviceName(),
        })
      } catch (error) {
        if (!cancelled) {
          setRoute(error?.code === 'session_expired'
            ? { step: 'signin' }
            : { step: 'restore-error' })
        }
        return
      }
      if (!cancelled) {
        setTokens(savedTokens)
        setRoute({ step: 'shell', machine: saved, restored: true })
      }
    })()
    return () => {
      cancelled = true
    }
  }, [target.api, target.issuer, dashboard?.machine, restoreAttempt])

  const linked = async (machine) => {
    const epoch = sessionEpoch.current
    const link = peer ?? (await loadPeer())
    let savedTokens = loadTokens()
    if (epoch !== sessionEpoch.current || !link || !savedTokens) {
      return false
    }
    setPeer(link)
    preloadWebShell()
    try {
      savedTokens = await accountTokens(target)
      await link.ensureDevice({
        api: target.api,
        accessToken: savedTokens.access,
        name: browserDeviceName(),
      })
    } catch {
      return false
    }
    savedTokens = loadTokens()
    if (epoch !== sessionEpoch.current || !savedTokens) return false
    saveDevice({ id: machine.id, name: machine.name })
    setTokens(savedTokens)
    setRoute({ step: 'shell', machine })
    return true
  }

  const signOut = () => {
    sessionEpoch.current++
    clearTokens()
    clearDevice()
    peer?.close?.()
    setTokens(null)
    setRoute({ step: 'signin' })
  }

  if (route.step === 'shell' && peer && tokens) {
    const loading = resolveWebBootState({
      phase: 'booting', pinnedMachine: Boolean(dashboard?.machine), machineName: route.machine.name, slow: slowBoot,
    })
    return (
      <StrictMode>
        <Suspense fallback={<WebLoadingScreen state={loading} onSignOut={signOut} />}>
          <WebShell
            machine={route.machine}
            bootDraftEnabled={route.restored && !embeddedAccount}
            pinnedMachine={Boolean(dashboard?.machine)}
            peer={peer}
            tokens={tokens}
            target={target}
            onSignOut={signOut}
            openDevices={dashboard?.openDevices}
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
      {route.step === 'signin' && <SignInSurface onLinked={linked} onSignOut={signOut} embeddedAccount={embeddedAccount} openDevices={dashboard?.openDevices} requestedMachine={dashboard?.machine} />}
    </StrictMode>
  )
}

async function boot() {
  if (relayPopupCallback()) return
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
        {pairing ? <PairedEntry pairing={pairing} /> : <WebRoot embeddedAccount={embeddedAccount} dashboard={dashboard} />}
      </RootBoundary>,
    )
  } catch {
    root.render(<main role="alert" className="web-embed-error">Open the console from your Moreweb Dashboard to continue.</main>)
  }
}

boot()

import { StrictMode, Suspense, lazy } from 'react'
import { createRoot } from 'react-dom/client'
import '@fontsource/inter/400.css'
import '@fontsource/inter/500.css'
import '@fontsource/inter/600.css'
import '@fontsource/geist-mono/400.css'
import 'katex/dist/katex.min.css'
import './base.css'
import './privacy.css'
import './overlay-entry.css'
import App from './App.jsx'
import RootBoundary from './RootBoundary.jsx'
import { restoreBootPrefs, watchAppearance } from './settings.js'
import { openLinksOutside } from './platform.js'
import { installPhoneShell } from './phone/native.js'
import { startUpdateChecks } from './updates.js'
import { isPopoutChatWindow } from './chat-windows.js'
import { findOverlay, overlayKind } from './overlay-entry.js'
import { bootLanguage } from './i18n/boot.js'
import { LanguageProvider } from './i18n/react.jsx'
import { installSoundUnlock } from './features/sounds/sounds.js'

// An overlay window shows one feature component in place of the app. Each is
// its own chunk, loaded only in the window that names it.
const overlay = overlayKind(window.location.search)
const load = findOverlay(import.meta.glob('./features/*/overlays/*.jsx'), overlay)
const Overlay = load ? lazy(load) : null
if (overlay) {
  document.documentElement.dataset.overlay = overlay
  // The console's startup screen has no place in a transparent window.
  document.getElementById('ui-recovery')?.remove()
}

// Before first paint: the persisted reduce-motion, density and privacy
// mode, so the app never flashes animated, mis-spaced or readable on a
// restart. The main window also comes back to where the person left it.
restoreBootPrefs(document, window.location, { reopen: !overlay && !isPopoutChatWindow() })
watchAppearance(document)
openLinksOutside(document)
installPhoneShell()
// Sound cues may only start after a gesture.
installSoundUnlock()
// The once-a-day look for a newer signed release (desktop main window only;
// pop-out conversation and overlay windows skip duplicate update timers).
if (!overlay && !isPopoutChatWindow()) startUpdateChecks()

// The language is settled first, so no other one flashes by.
bootLanguage({ windowKind: overlay }).finally(() => {
  createRoot(document.getElementById('root')).render(
    <StrictMode>
      <RootBoundary>
        <LanguageProvider>
          {() => (overlay ? <Suspense>{Overlay && <Overlay />}</Suspense> : <App />)}
        </LanguageProvider>
      </RootBoundary>
    </StrictMode>,
  )
})

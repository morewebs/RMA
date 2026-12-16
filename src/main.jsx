import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import '@fontsource/inter/400.css'
import '@fontsource/inter/500.css'
import '@fontsource/inter/600.css'
import '@fontsource/geist-mono/400.css'
import 'katex/dist/katex.min.css'
import './base.css'
import './privacy.css'
import App from './App.jsx'
import RootBoundary from './RootBoundary.jsx'
import { restoreBootPrefs } from './settings.js'
import { isIOS, openLinksOutside, prepareIOSShell } from './platform.js'
import { installVisualViewportKeyboardPin } from './web/pwa.js'
import { startUpdateChecks } from './updates.js'
import { isPopoutChatWindow } from './chat-windows.js'

// Before first paint: the persisted reduce-motion, density and privacy
// mode, so the app never flashes animated, mis-spaced or readable on a
// restart.
restoreBootPrefs(document, window.location)
openLinksOutside(document)
// The iPhone app: edge to edge, kept clear of the notch, the home indicator
// and the keyboard (--vv-keyboard-offset).
if (isIOS) {
  prepareIOSShell(document)
  installVisualViewportKeyboardPin(window, document)
}
// The once-a-day look for a newer signed release (desktop main window only;
// pop-out conversation windows skip duplicate update timers).
if (!isPopoutChatWindow()) startUpdateChecks()

createRoot(document.getElementById('root')).render(
  <StrictMode>
    <RootBoundary>
      <App />
    </RootBoundary>
  </StrictMode>,
)

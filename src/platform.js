// Where the console runs. The phone apps (Android and iOS) have no window
// chrome and no tray, and a phone runs no chats of its own - it drives the
// user's machines - so on a phone the console is Cloud only. A browser can
// try the phone layout with `?mobile`.

import { requestBrowser } from './browser-placement.js'
import { loadPrefs } from './settings.js'
import { toastStore } from './toasts.js'

export const hasTauri = typeof window !== 'undefined' && !!window.__TAURI_INTERNALS__

// Tauri's shell plugin intercepts _blank on body and prevents the click
// before openLinksOutside sees it. Only the web console needs a new tab.
export const webLinkTarget = hasTauri ? '_self' : '_blank'

/** The app on an iPhone (the iOS app ships for iPhone only). */
export function isIOSAgent(userAgent) {
  return /\b(iPhone|iPod)\b/.test(String(userAgent ?? ''))
}

/** The phone apps: Android, or iOS. */
export function isPhoneAgent(userAgent) {
  return /Android/i.test(String(userAgent ?? '')) || isIOSAgent(userAgent)
}

export const isIOS = typeof window !== 'undefined' && hasTauri && isIOSAgent(navigator.userAgent)

export const isMobile =
  typeof window !== 'undefined' &&
  ((hasTauri && isPhoneAgent(navigator.userAgent)) ||
    new URLSearchParams(window.location.search).has('mobile'))

/**
 * A web address this console will hand to a browser, or nothing.
 *
 * A plugin catalog's `homepage` is text from the catalog and may name any
 * scheme: a `file:` link, or a protocol some program installed on this
 * computer registered. On a phone the shell passes the URL to the system
 * handler for that scheme, and a new tab in the desktop webview is not
 * meant for anything but a page either, so only http(s) leaves the app.
 */
export function webLink(url) {
  const text = String(url ?? '').trim()
  return /^https?:\/\/\S/i.test(text) ? text : null
}

/**
 * Opens a web page outside the console. On phones the shell handles Cloud
 * sign-in and opens ordinary links in the phone's browser. Anything that is
 * not a web address is refused here rather than at each caller, so no surface can hand a
 * `file:` link to the system; the refusal throws, so a caller that meant
 * to open a page reports it instead of pretending it did.
 *
 * Resolves true when the page was handed over, false when the browser
 * refused it (a blocked popup), which is the one case a caller can still
 * do something about - offering the link instead.
 */
export async function openExternal(url, { signIn = false } = {}) {
  const page = webLink(url)
  if (!page) throw new Error(`${JSON.stringify(String(url ?? ''))} is not a web address`)
  if (!hasTauri) return Boolean(window.open(page, '_blank', 'noopener,noreferrer'))

  const { invoke } = await import('@tauri-apps/api/core')
  const request = isMobile
    ? { command: 'open_url', payload: { url: page, signIn } }
    : { command: 'browser_open_external', payload: { url: page } }
  await invoke(request.command, request.payload)
  return true
}

/**
 * In the desktop and phone apps, clicking an http(s) link opens it in the
 * OS default browser (or RMA's built-in browser when chosen in Settings >
 * Browsing & privacy). Desktop webviews do not open `target="_blank"` windows,
 * and mobile webviews have no tabs, so following a link in place would do
 * nothing or replace the console.
 *
 * Uses the bubble phase so component `onClick` handlers that call
 * `preventDefault()` keep control of their own links.
 */
export function openLinksOutside(doc) {
  if (!hasTauri) return
  doc.addEventListener('click', (e) => {
    if (e.defaultPrevented || (e.button !== undefined && e.button !== 0)) return
    const link = e.target instanceof Element ? e.target.closest('a[href]') : null
    if (!link || !/^https?:\/\//i.test(link.getAttribute('href') ?? '')) return
    const page = webLink(link.href)
    if (!page) return
    e.preventDefault()
    if (!isIOS && loadPrefs().open_links_in === 'browser') {
      requestBrowser({ chatId: null, url: page })
    } else {
      openExternal(page).catch(() => {
        toastStore.push({ tone: 'red', title: 'Could not open your browser', body: page })
      })
    }
  })
}

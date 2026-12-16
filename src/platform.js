// Where the console runs. The phone apps (Android and iOS) have no window
// chrome and no tray, and a phone runs no chats of its own - it drives the
// user's machines - so on a phone the console is Cloud only. A browser can
// try the phone layout with `?mobile`.

export const hasTauri = typeof window !== 'undefined' && !!window.__TAURI_INTERNALS__

/** The app on an iPhone (the iOS app ships for iPhone only). */
export function isIOSAgent(userAgent) {
  return /\b(iPhone|iPod)\b/.test(String(userAgent ?? ''))
}

/** The phone apps: Android, or iOS. */
export function isPhoneAgent(userAgent) {
  return /Android/i.test(String(userAgent ?? '')) || isIOSAgent(userAgent)
}

export const isIOS = typeof window !== 'undefined' && hasTauri && isIOSAgent(navigator.userAgent)

/**
 * The iPhone app's web view runs edge to edge: `viewport-fit=cover` makes
 * WebKit report the notch, status bar and home indicator as
 * `env(safe-area-inset-*)`, and `data-ios-shell` pads the page by them
 * (src/base.css), as the Android shell pads its view. The shell turns off
 * UIKit's own inset (src-tauri/src/mobile.rs), so nothing moves twice.
 */
export function prepareIOSShell(doc) {
  const meta = doc.querySelector('meta[name="viewport"]')
  if (meta && !/viewport-fit\s*=\s*cover/.test(meta.content)) {
    meta.content = `${meta.content}, viewport-fit=cover`
  }
  doc.documentElement.dataset.iosShell = ''
}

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
 * Opens a web page outside the app. In the Android app the shell does it
 * (Cloud's sign-in in an in-app browser tab, anything else in the phone's
 * browser); elsewhere a new tab. Anything that is not a web address is
 * refused here rather than at each caller, so no surface can hand a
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
 * In the Android app a link that would open a new tab opens in the phone's
 * browser instead: the webview has no tabs, and following it would replace
 * the console.
 */
export function openLinksOutside(doc) {
  if (!isMobile || !hasTauri) return
  doc.addEventListener(
    'click',
    (e) => {
      const link = e.target instanceof Element ? e.target.closest('a[href]') : null
      if (!link || !/^https?:\/\//i.test(link.getAttribute('href') ?? '')) return
      e.preventDefault()
      openExternal(link.href).catch(() => {})
    },
    true,
  )
}

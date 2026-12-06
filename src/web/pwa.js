// Pure PWA, Web Push subscription, and mobile visualViewport keyboard pinning
// helpers for the OpenRemote web console.

import { consoleError } from '../error-copy.js'

const BASE64_ALPHABET = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/'
const KEYBOARD_MIN_PX = 60

/**
 * Returns true when the page is running inside an installed Home Screen /
 * standalone PWA window rather than a regular browser tab.
 */
export function isStandaloneDisplay(win = globalThis.window, nav = globalThis.navigator) {
  if (nav && nav.standalone === true) return true
  if (win && typeof win.matchMedia === 'function') {
    try {
      return Boolean(win.matchMedia('(display-mode: standalone)').matches)
    } catch {
      return false
    }
  }
  return false
}

/**
 * Detects iOS / iPadOS Safari where Web Push requires installing the page to
 * the Home Screen first.
 */
export function isIosSafari(nav = globalThis.navigator) {
  if (!nav || typeof nav.userAgent !== 'string') return false
  const ua = nav.userAgent
  const iosDevice = /iPhone|iPad|iPod/i.test(ua)
    || (ua.includes('Macintosh') && Number(nav.maxTouchPoints || 0) > 1)
  if (!iosDevice) return false
  const isSafari = /Safari/i.test(ua) && !/CriOS|FxiOS|EdgiOS|OPiOS/i.test(ua)
  return isSafari
}

/**
 * Inspects browser Web Push capabilities and iOS Home Screen prerequisites.
 */
export function detectPushSupport(
  win = globalThis.window,
  nav = globalThis.navigator,
  notificationApi = globalThis.Notification,
) {
  const serviceWorker = Boolean(nav && 'serviceWorker' in nav && nav.serviceWorker)
  const pushManager = Boolean(win && 'PushManager' in win)
  const notifications = Boolean(notificationApi && typeof notificationApi.requestPermission === 'function')
  const permission = notifications && typeof notificationApi.permission === 'string'
    ? notificationApi.permission
    : 'unsupported'
  const standalone = isStandaloneDisplay(win, nav)
  const iosInstallRequired = isIosSafari(nav) && !standalone

  let reason = null
  if (iosInstallRequired) {
    reason = 'Add OpenRemote to your Home Screen first to turn on push notifications on iOS.'
  } else if (!serviceWorker || !pushManager || !notifications) {
    reason = 'This browser does not support Web Push notifications.'
  } else if (permission === 'denied') {
    reason = 'Notifications are blocked in this browser. Allow them in site settings to re-enable.'
  }

  return {
    supported: serviceWorker && pushManager && notifications && !iosInstallRequired,
    serviceWorker,
    pushManager,
    notifications,
    permission,
    standalone,
    iosInstallRequired,
    reason,
  }
}

/**
 * Decodes a URL-safe base64 VAPID public key (padded or unpadded) into a
 * Uint8Array suitable for `PushManager.subscribe({ applicationServerKey })`.
 */
export function urlBase64ToUint8Array(base64Url) {
  if (typeof base64Url !== 'string') {
    throw consoleError('The push server key is missing or not a string')
  }
  const clean = base64Url.trim().replace(/-/g, '+').replace(/_/g, '/')
  if (!clean) {
    throw consoleError('The push server key is empty')
  }
  if (!/^[A-Za-z0-9+/]+=*$/.test(clean) || clean.length % 4 === 1) {
    throw consoleError('The push server key is not valid base64url')
  }
  const padded = clean + '='.repeat((4 - (clean.length % 4)) % 4)
  let padding = 0
  if (padded.endsWith('==')) padding = 2
  else if (padded.endsWith('=')) padding = 1

  const outLen = (padded.length / 4) * 3 - padding
  const out = new Uint8Array(outLen)
  let outIdx = 0

  for (let i = 0; i < padded.length; i += 4) {
    const c0 = BASE64_ALPHABET.indexOf(padded[i])
    const c1 = BASE64_ALPHABET.indexOf(padded[i + 1])
    const c2 = padded[i + 2] === '=' ? 0 : BASE64_ALPHABET.indexOf(padded[i + 2])
    const c3 = padded[i + 3] === '=' ? 0 : BASE64_ALPHABET.indexOf(padded[i + 3])
    if (c0 < 0 || c1 < 0 || c2 < 0 || c3 < 0) {
      throw consoleError('The push server key contains an invalid character')
    }
    const triple = (c0 << 18) | (c1 << 12) | (c2 << 6) | c3
    if (outIdx < outLen) out[outIdx++] = (triple >> 16) & 0xff
    if (outIdx < outLen) out[outIdx++] = (triple >> 8) & 0xff
    if (outIdx < outLen) out[outIdx++] = triple & 0xff
  }
  return out
}

/**
 * Encodes raw bytes as unpadded URL-safe base64.
 */
export function uint8ArrayToBase64Url(input) {
  const bytes = input instanceof Uint8Array ? input : new Uint8Array(input)
  let out = ''
  for (let i = 0; i < bytes.length; i += 3) {
    const b0 = bytes[i]
    const has1 = i + 1 < bytes.length
    const has2 = i + 2 < bytes.length
    const b1 = has1 ? bytes[i + 1] : 0
    const b2 = has2 ? bytes[i + 2] : 0
    const triple = (b0 << 16) | (b1 << 8) | b2
    out += BASE64_ALPHABET[(triple >> 18) & 0x3f]
    out += BASE64_ALPHABET[(triple >> 12) & 0x3f]
    if (has1) out += BASE64_ALPHABET[(triple >> 6) & 0x3f]
    if (has2) out += BASE64_ALPHABET[triple & 0x3f]
  }
  return out.replace(/\+/g, '-').replace(/\//g, '_')
}

/**
 * Extracts a daemon-ready `RegisterSubscriptionRequest` payload from a browser
 * `PushSubscription` object.
 */
export function serializePushSubscription(subscription, label) {
  if (!subscription || typeof subscription.endpoint !== 'string' || !subscription.endpoint) {
    throw consoleError('The browser returned an incomplete push subscription')
  }
  const json = typeof subscription.toJSON === 'function' ? subscription.toJSON() : null
  let p256dh = json?.keys?.p256dh || ''
  let auth = json?.keys?.auth || ''

  if (!p256dh && typeof subscription.getKey === 'function') {
    const raw = subscription.getKey('p256dh')
    if (raw) p256dh = uint8ArrayToBase64Url(new Uint8Array(raw))
  }
  if (!auth && typeof subscription.getKey === 'function') {
    const raw = subscription.getKey('auth')
    if (raw) auth = uint8ArrayToBase64Url(new Uint8Array(raw))
  }

  if (!p256dh || !auth) {
    throw consoleError('The browser push subscription did not include encryption keys')
  }

  const payload = {
    platform: 'web_push',
    endpoint: subscription.endpoint,
    p256dh,
    auth,
  }
  if (typeof label === 'string' && label.trim()) {
    payload.label = label.trim()
  }
  return payload
}

/**
 * Registers the OpenRemote Service Worker when supported by the browser.
 */
export async function registerServiceWorker(swUrl = './sw.js', nav = globalThis.navigator) {
  if (!nav?.serviceWorker || typeof nav.serviceWorker.register !== 'function') {
    throw consoleError('Service workers are not available in this browser')
  }
  const registration = await nav.serviceWorker.register(swUrl)
  if (nav.serviceWorker.ready) {
    try {
      return await nav.serviceWorker.ready
    } catch {
      return registration
    }
  }
  return registration
}

/**
 * Requests notification permission if needed, subscribes via `PushManager`,
 * and optionally forwards the serialized subscription to `onRegister`.
 */
export async function subscribeWebPush({
  vapidPublicKey,
  swUrl = './sw.js',
  label,
  win = globalThis.window,
  nav = globalThis.navigator,
  notificationApi = globalThis.Notification,
  onRegister,
} = {}) {
  const support = detectPushSupport(win, nav, notificationApi)
  if (!support.supported) {
    throw consoleError(support.reason || 'Push notifications are not available in this browser')
  }

  let permission = notificationApi.permission
  if (permission === 'default') {
    permission = await notificationApi.requestPermission()
  }
  if (permission !== 'granted') {
    throw consoleError('Notification permission was not granted')
  }

  const applicationServerKey = urlBase64ToUint8Array(vapidPublicKey)
  const registration = await registerServiceWorker(swUrl, nav)
  const existing = await registration.pushManager.getSubscription()
  const subscription = existing
    || (await registration.pushManager.subscribe({
      userVisibleOnly: true,
      applicationServerKey,
    }))

  const serialized = serializePushSubscription(subscription, label)
  if (typeof onRegister === 'function') {
    await onRegister(serialized)
  }
  return serialized
}

/**
 * Unsubscribes the active browser `PushSubscription`, if any, and notifies
 * `onUnregister` with the removed endpoint.
 */
export async function unsubscribeWebPush({
  swUrl = './sw.js',
  nav = globalThis.navigator,
  onUnregister,
} = {}) {
  if (!nav?.serviceWorker) {
    return { unsubscribed: false, endpoint: null }
  }
  let registration = null
  if (typeof nav.serviceWorker.getRegistration === 'function') {
    registration = await nav.serviceWorker.getRegistration(swUrl)
  }
  if (!registration && nav.serviceWorker.ready) {
    registration = await nav.serviceWorker.ready
  }
  const subscription = await registration?.pushManager?.getSubscription?.()
  if (!subscription) {
    return { unsubscribed: false, endpoint: null }
  }
  const endpoint = subscription.endpoint || null
  const removed = await subscription.unsubscribe()
  if (removed && typeof onUnregister === 'function') {
    await onUnregister(endpoint)
  }
  return { unsubscribed: Boolean(removed), endpoint }
}

/**
 * Computes the virtual-keyboard occlusion height in CSS pixels. Small height
 * changes below `minThresholdPx` (such as mobile address-bar collapse or
 * desktop zoom rounding) return 0 so layouts stay rock-steady.
 */
export function computeKeyboardOffset(visualViewport, innerHeight, minThresholdPx = KEYBOARD_MIN_PX) {
  if (!visualViewport || typeof visualViewport.height !== 'number' || typeof innerHeight !== 'number') {
    return 0
  }
  const offsetTop = typeof visualViewport.offsetTop === 'number' ? visualViewport.offsetTop : 0
  const raw = Math.round(innerHeight - visualViewport.height - offsetTop)
  if (!Number.isFinite(raw) || raw < minThresholdPx) {
    return 0
  }
  return raw
}

/**
 * Tracks `window.visualViewport` resize/scroll events and maintains
 * `--vv-keyboard-offset` on `document.documentElement` so the mobile composer
 * stays pinned above iOS and Android soft keyboards without shifting desktop
 * layouts. Returns a cleanup function.
 */
export function installVisualViewportKeyboardPin(
  win = globalThis.window,
  doc = globalThis.document,
) {
  const rootStyle = doc?.documentElement?.style
  if (!rootStyle || typeof rootStyle.setProperty !== 'function') {
    return () => {}
  }

  const vv = win?.visualViewport
  if (!vv || typeof vv.addEventListener !== 'function') {
    rootStyle.setProperty('--vv-keyboard-offset', '0px')
    return () => {
      rootStyle.setProperty('--vv-keyboard-offset', '0px')
    }
  }

  let lastApplied = ''
  const sync = () => {
    const px = computeKeyboardOffset(vv, win.innerHeight)
    const next = `${px}px`
    if (next !== lastApplied) {
      rootStyle.setProperty('--vv-keyboard-offset', next)
      lastApplied = next
    }
  }

  sync()
  vv.addEventListener('resize', sync)
  vv.addEventListener('scroll', sync)
  if (typeof win.addEventListener === 'function') {
    win.addEventListener('orientationchange', sync)
  }

  return () => {
    vv.removeEventListener('resize', sync)
    vv.removeEventListener('scroll', sync)
    if (typeof win.removeEventListener === 'function') {
      win.removeEventListener('orientationchange', sync)
    }
    rootStyle.setProperty('--vv-keyboard-offset', '0px')
  }
}

import assert from 'node:assert/strict'
import test from 'node:test'
import { existsSync, readFileSync } from 'node:fs'

import { errorCopy } from '../error-copy.js'
import {
  computeKeyboardOffset,
  detectPushSupport,
  installVisualViewportKeyboardPin,
  isIosSafari,
  isStandaloneDisplay,
  serializePushSubscription,
  subscribeWebPush,
  uint8ArrayToBase64Url,
  unsubscribeWebPush,
  urlBase64ToUint8Array,
} from './pwa.js'

const ROOT = new URL('../../', import.meta.url)
const read = (rel) => readFileSync(new URL(rel, ROOT), 'utf8')

test('urlBase64ToUint8Array decodes padded and unpadded VAPID keys and rejects bad input', () => {
  const bytes = new Uint8Array([0x04, 0xfb, 0xff, 0x00, 0x10, 0x7f, 0x80, 0xfe])
  const encoded = uint8ArrayToBase64Url(bytes)
  assert.ok(!encoded.includes('+'))
  assert.ok(!encoded.includes('/'))
  assert.ok(!encoded.includes('='))

  assert.deepEqual(urlBase64ToUint8Array(encoded), bytes)
  assert.deepEqual(urlBase64ToUint8Array(`${encoded}=`), bytes)

  for (const bad of ['', '   ', 'not!valid', 'abcde', null]) {
    assert.throws(() => urlBase64ToUint8Array(bad), (err) => {
      assert.equal(err.voice, 'console')
      assert.match(errorCopy(err), /^The console could not do this:/)
      return true
    })
  }
})

test('detectPushSupport flags iOS Safari tab for Home Screen install and allows standalone iOS', () => {
  const iosNav = {
    userAgent: 'Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1',
    maxTouchPoints: 5,
    serviceWorker: { register: async () => ({}) },
  }
  const winTab = {
    PushManager: {},
    matchMedia: () => ({ matches: false }),
  }
  const notif = { permission: 'default', requestPermission: async () => 'granted' }

  assert.equal(isIosSafari(iosNav), true)
  assert.equal(isStandaloneDisplay(winTab, iosNav), false)
  const tabSupport = detectPushSupport(winTab, iosNav, notif)
  assert.equal(tabSupport.iosInstallRequired, true)
  assert.equal(tabSupport.supported, false)
  assert.match(tabSupport.reason, /Home Screen/)

  const winStandalone = {
    PushManager: {},
    matchMedia: (q) => ({ matches: q === '(display-mode: standalone)' }),
  }
  assert.equal(isStandaloneDisplay(winStandalone, iosNav), true)
  const standaloneSupport = detectPushSupport(winStandalone, iosNav, notif)
  assert.equal(standaloneSupport.iosInstallRequired, false)
  assert.equal(standaloneSupport.supported, true)
})

test('subscribeWebPush and unsubscribeWebPush handle permission, keys, and callbacks', async () => {
  const keyBytes = new Uint8Array(65).fill(7)
  const vapid = uint8ArrayToBase64Url(keyBytes)

  let activeSub = null
  const registered = []
  const unregistered = []

  const fakeSub = {
    endpoint: 'https://fcm.googleapis.com/fcm/send/demo-1',
    getKey(name) {
      if (name === 'p256dh') return new Uint8Array([1, 2, 3, 4]).buffer
      if (name === 'auth') return new Uint8Array([5, 6, 7, 8]).buffer
      return null
    },
    async unsubscribe() {
      activeSub = null
      return true
    },
  }

  const fakeRegistration = {
    pushManager: {
      async getSubscription() {
        return activeSub
      },
      async subscribe(opts) {
        assert.equal(opts.userVisibleOnly, true)
        assert.deepEqual(opts.applicationServerKey, keyBytes)
        activeSub = fakeSub
        return fakeSub
      },
    },
  }

  const nav = {
    userAgent: 'Mozilla/5.0 Chrome/130.0',
    serviceWorker: {
      register: async () => fakeRegistration,
      getRegistration: async () => fakeRegistration,
      ready: Promise.resolve(fakeRegistration),
    },
  }
  const win = { PushManager: {}, matchMedia: () => ({ matches: false }) }
  const notif = {
    permission: 'default',
    async requestPermission() {
      this.permission = 'granted'
      return 'granted'
    },
  }

  const sub = await subscribeWebPush({
    vapidPublicKey: vapid,
    label: 'Pixel 9',
    win,
    nav,
    notificationApi: notif,
    onRegister: async (payload) => registered.push(payload),
  })
  assert.equal(sub.platform, 'web_push')
  assert.equal(sub.endpoint, fakeSub.endpoint)
  assert.equal(sub.label, 'Pixel 9')
  assert.equal(sub.p256dh, uint8ArrayToBase64Url(new Uint8Array([1, 2, 3, 4])))
  assert.equal(sub.auth, uint8ArrayToBase64Url(new Uint8Array([5, 6, 7, 8])))
  assert.equal(registered.length, 1)

  const removed = await unsubscribeWebPush({
    nav,
    onUnregister: async (ep) => unregistered.push(ep),
  })
  assert.deepEqual(removed, { unsubscribed: true, endpoint: fakeSub.endpoint })
  assert.deepEqual(unregistered, [fakeSub.endpoint])

  // Missing keys throw a consoleError.
  assert.throws(() => serializePushSubscription({ endpoint: 'https://example.com/p' }))
})

test('installVisualViewportKeyboardPin tracks soft keyboard height and resets cleanly on desktop and cleanup', () => {
  assert.equal(computeKeyboardOffset({ height: 800, offsetTop: 0 }, 840), 0)
  assert.equal(computeKeyboardOffset({ height: 500, offsetTop: 0 }, 840), 340)
  assert.equal(computeKeyboardOffset({ height: 500, offsetTop: 20 }, 840), 320)

  const props = new Map()
  const doc = {
    documentElement: {
      style: {
        setProperty(k, v) {
          props.set(k, v)
        },
      },
    },
  }

  // Desktop without visualViewport keeps 0px.
  const cleanDesktop = installVisualViewportKeyboardPin({ innerHeight: 900 }, doc)
  assert.equal(props.get('--keyboard-height'), '0px')
  cleanDesktop()

  // Mobile with visualViewport updates on resize and cleans up listeners.
  const listeners = new Map()
  const vv = {
    height: 840,
    offsetTop: 0,
    addEventListener(ev, fn) {
      listeners.set(ev, fn)
    },
    removeEventListener(ev, fn) {
      if (listeners.get(ev) === fn) listeners.delete(ev)
    },
  }
  const win = {
    innerHeight: 840,
    visualViewport: vv,
    addEventListener() {},
    removeEventListener() {},
  }

  const uninstall = installVisualViewportKeyboardPin(win, doc)
  assert.equal(props.get('--keyboard-height'), '0px')

  vv.height = 520
  listeners.get('resize')()
  assert.equal(props.get('--keyboard-height'), '320px')

  uninstall()
  assert.equal(props.get('--keyboard-height'), '0px')
  assert.equal(listeners.size, 0)
})

test('PWA manifest, service worker, web.html, CSS, and WebPushSection satisfy conventions', () => {
  const manifest = JSON.parse(read('public/manifest.webmanifest'))
  assert.equal(manifest.name, 'RMA')
  const canvas = read('src/palette.css').match(/--surface-canvas: (#[0-9a-f]{6});/i)?.[1]
  assert.ok(canvas)
  assert.equal(manifest.theme_color, canvas)
  assert.equal(manifest.background_color, canvas)
  assert.equal(manifest.display, 'standalone')
  assert.ok(Array.isArray(manifest.icons) && manifest.icons.length > 0)
  for (const icon of manifest.icons) {
    const cleanPath = icon.src.replace(/^\.\//, '').replace(/^\//, '')
    assert.ok(
      existsSync(new URL(`public/${cleanPath}`, ROOT)),
      `manifest icon missing in public/: ${icon.src}`,
    )
  }

  const sw = read('public/sw.js')
  assert.match(sw, /addEventListener\('install'/)
  assert.match(sw, /addEventListener\('activate'/)
  assert.match(sw, /addEventListener\('push'/)
  assert.match(sw, /addEventListener\('notificationclick'/)
  assert.match(sw, /addEventListener\('fetch'/)

  const html = read('web.html')
  assert.match(html, /viewport-fit=cover/)
  assert.match(html, /rel="manifest"\s+href="\/manifest\.webmanifest"/)
  assert.match(html, /name="apple-mobile-web-app-capable"\s+content="yes"/)
  assert.equal(html.match(/name="theme-color"\s+content="([^"]+)"/)?.[1], canvas)

  const css = read('src/web/web-shell.css')
  assert.match(read('src/palette.css'), /--safe-bottom: env\(safe-area-inset-bottom/)
  assert.match(read('src/phone/phone.css'), /--keyboard-height/)
  assert.match(css, /@media \(prefers-reduced-motion: reduce\)/)
  assert.match(css, /html\[data-reduce-motion\]/)

  const section = read('src/web/WebPushSection.jsx')
  assert.match(section, /import Toggle from '\.\.\/Toggle\.jsx'/)
  assert.match(section, /import \{ errorCopy \} from '\.\.\/error-copy\.js'/)
  assert.match(section, /errorCopy\(err\)/)
  assert.doesNotMatch(section, /<select\b/)
  assert.doesNotMatch(section, /\bharness\b/i)

  for (const rel of [
    'public/manifest.webmanifest',
    'public/sw.js',
    'web.html',
    'src/web/pwa.js',
    'src/web/pwa.test.js',
    'src/web/web-shell.css',
    'src/web/WebPushSection.jsx',
  ]) {
    const text = read(rel)
    assert.equal(text.includes('\u2014'), false, `em dash found in ${rel}`)
    assert.equal(text.includes('\u2013'), false, `en dash found in ${rel}`)
  }
})

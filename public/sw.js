// Cache only fingerprinted UI assets. The document and live requests stay on
// the network, so a reload can see a new build and never opens a cached account.

const UI_CACHE = 'rma-web-ui-v1'
const UI_CACHE_LIMIT = 160
const ASSET_TYPES = {
  css: ['text/css'],
  js: ['text/javascript', 'application/javascript'],
  mjs: ['text/javascript', 'application/javascript'],
  wasm: ['application/wasm'],
  woff: ['font/woff', 'application/font-woff'],
  woff2: ['font/woff2'],
  ttf: ['font/ttf', 'application/x-font-ttf'],
  ico: ['image/vnd.microsoft.icon', 'image/x-icon'],
  svg: ['image/svg+xml'],
  png: ['image/png'],
  webp: ['image/webp'],
}

function uiAssetTypes(request) {
  if (request.method !== 'GET' || request.mode === 'navigate' || request.cache === 'no-store'
      || request.headers.has('authorization') || request.headers.has('range')) return null
  const scope = new URL(self.registration.scope)
  const url = new URL(request.url)
  const prefix = `${scope.pathname}assets/`
  if (url.origin !== scope.origin || url.search || !url.pathname.startsWith(prefix)) return null
  const asset = url.pathname.slice(prefix.length).match(/^[\w.-]+-[\w-]{8}\.([a-z0-9]+)$/)
  return asset && Object.hasOwn(ASSET_TYPES, asset[1]) ? ASSET_TYPES[asset[1]] : null
}

async function storeUiAsset(cache, request, response) {
  await cache.put(request, response)
  const keys = await cache.keys()
  await Promise.all(keys.slice(0, Math.max(0, keys.length - UI_CACHE_LIMIT)).map((key) => cache.delete(key)))
}

async function getUiAsset(request, types) {
  let cache
  try {
    cache = await caches.open(UI_CACHE)
    const cached = await cache.match(request)
    if (cached) return { response: cached }
  } catch {
    // Browsing and the HTTP cache still work without Cache Storage.
  }
  const response = await fetch(request)
  const type = response.headers.get('content-type')?.split(';', 1)[0].trim().toLowerCase()
  const control = response.headers.get('cache-control') ?? ''
  const stored = cache && response.status === 200 && !response.redirected && types.includes(type)
    && !/\b(?:private|no-store)\b/i.test(control)
    ? storeUiAsset(cache, request, response.clone()).catch(() => {})
    : undefined
  return { response, stored }
}

self.addEventListener('fetch', (event) => {
  const types = uiAssetTypes(event.request)
  if (!types) return
  const asset = getUiAsset(event.request, types)
  event.respondWith(asset.then(({ response }) => response))
  event.waitUntil(asset.then(({ stored }) => stored).catch(() => {}))
})

const EVENT_COPY = {
  approval_needed: {
    title: 'RMA - Approval needed',
    body: 'An App is waiting for your approval.',
    actions: [
      { action: 'approve', title: 'Approve' },
      { action: 'deny', title: 'Deny' },
      { action: 'open', title: 'Open' },
    ],
  },
  question: {
    title: 'RMA - Question waiting',
    body: 'An App asked a question in your workspace.',
    actions: [{ action: 'open', title: 'Open' }],
  },
  turn_done: {
    title: 'RMA - Turn finished',
    body: 'Your App finished its run.',
    actions: [{ action: 'open', title: 'Open' }],
  },
  automation_failed: {
    title: 'RMA - Automation failed',
    body: 'A scheduled run needs attention.',
    actions: [{ action: 'open', title: 'Open' }],
  },
}

const DEFAULT_COPY = {
  title: 'RMA',
  body: 'New activity in your workspace.',
  actions: [{ action: 'open', title: 'Open' }],
}

self.addEventListener('install', () => {
  self.skipWaiting()
})

self.addEventListener('activate', (event) => {
  event.waitUntil(self.clients.claim())
})

function parsePushPayload(event) {
  if (!event.data) return {}
  try {
    const parsed = event.data.json()
    return parsed && typeof parsed === 'object' ? parsed : {}
  } catch {
    return {}
  }
}

self.addEventListener('push', (event) => {
  const payload = parsePushPayload(event)
  const eventType = typeof payload.event_type === 'string' ? payload.event_type : ''
  const template = EVENT_COPY[eventType] || DEFAULT_COPY
  const chatIdHash = typeof payload.chat_id_hash === 'string' ? payload.chat_id_hash : ''
  const targetUrl = new URL('./', self.registration.scope).href

  const options = {
    body: template.body,
    icon: new URL('./app-icon.svg', self.registration.scope).href,
    badge: new URL('./app-icon.svg', self.registration.scope).href,
    tag: chatIdHash ? `openremote-${eventType || 'event'}-${chatIdHash.slice(0, 12)}` : 'openremote-event',
    renotify: true,
    requireInteraction: eventType === 'approval_needed' || eventType === 'question',
    data: {
      eventType,
      chatIdHash,
      url: targetUrl,
    },
  }

  // Notification actions are supported on Chromium and Android; Safari ignores
  // or restricts unknown options, so only attach when non-empty.
  if (Array.isArray(template.actions) && template.actions.length > 0) {
    options.actions = template.actions
  }

  event.waitUntil(self.registration.showNotification(template.title, options))
})

self.addEventListener('notificationclick', (event) => {
  event.notification.close()
  const data = event.notification.data || {}
  const action = event.action || 'open'
  const baseUrl = typeof data.url === 'string' && data.url ? data.url : new URL('./', self.registration.scope).href
  const target = new URL(baseUrl)
  if (data.chatIdHash || action !== 'open') {
    const params = new URLSearchParams()
    if (data.chatIdHash) params.set('chatHash', String(data.chatIdHash))
    if (data.eventType) params.set('event', String(data.eventType))
    if (action) params.set('pushAction', String(action))
    target.hash = `push?${params.toString()}`
  }

  event.waitUntil(
    self.clients.matchAll({ type: 'window', includeUncontrolled: true }).then((windowClients) => {
      for (const client of windowClients) {
        if (client.url && client.url.startsWith(self.registration.scope)) {
          client.postMessage({
            type: 'openremote:push-action',
            action,
            eventType: data.eventType || '',
            chatIdHash: data.chatIdHash || '',
          })
          if (typeof client.focus === 'function') {
            return client.focus()
          }
          return undefined
        }
      }
      if (typeof self.clients.openWindow === 'function') {
        return self.clients.openWindow(target.href)
      }
      return undefined
    }),
  )
})

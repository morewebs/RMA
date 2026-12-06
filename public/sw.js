// OpenRemote minimal Service Worker for Web Push notifications and standalone
// launch focus. Deliberately omits aggressive HTML or bundle caching so web
// console updates take effect immediately on reload.

const EVENT_COPY = {
  approval_needed: {
    title: 'OpenRemote - Approval needed',
    body: 'An App is waiting for your approval.',
    actions: [
      { action: 'approve', title: 'Approve' },
      { action: 'deny', title: 'Deny' },
      { action: 'open', title: 'Open' },
    ],
  },
  question: {
    title: 'OpenRemote - Question waiting',
    body: 'An App asked a question in your workspace.',
    actions: [{ action: 'open', title: 'Open' }],
  },
  turn_done: {
    title: 'OpenRemote - Turn finished',
    body: 'Your App finished its run.',
    actions: [{ action: 'open', title: 'Open' }],
  },
  automation_failed: {
    title: 'OpenRemote - Automation failed',
    body: 'A scheduled run needs attention.',
    actions: [{ action: 'open', title: 'Open' }],
  },
}

const DEFAULT_COPY = {
  title: 'OpenRemote',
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

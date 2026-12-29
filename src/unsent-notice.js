// A message whose New chat page was left before it failed. A card says so, and
// brings the person back to it.

import { requestApp } from './app-requests.js'
import { composerChatId } from './composer-scope.js'
import { outbox } from './outbox.js'
import { toastStore } from './toasts.js'

const CARD = 'message-unsent'

let asked = null
const listeners = new Set()
const ask = (key) => {
  asked = key
  for (const listener of listeners) listener()
}

/// The New chat box whose message the person asked to see.
export const unsentAsked = {
  read: () => asked,
  subscribe: (listener) => {
    listeners.add(listener)
    return () => listeners.delete(listener)
  },
}

/// The New chat page at `key` is on screen, and shows what was asked for.
export function takeUnsent(key) {
  outbox.move(asked, key, { all: true, same: true })
  ask(null)
  toastStore.dismissKey(CARD)
}

export function showUnsent(key, id) {
  const message = outbox.list(key).find((each) => each.id === id)
  if (!message) return
  const chatId = composerChatId(key)
  if (chatId !== 'new') return tellUnsent(chatId, message.why)
  push(message.why, () => {
    ask(key)
    requestApp('view', { id: 'new' })
  })
}

/// A message of a chat that is not on screen was not sent.
export const tellUnsent = (chatId, why) => push(why, () => requestApp('view', { id: chatId }))

function push(why, run) {
  toastStore.push({
    key: CARD, tone: 'attention', sticky: true, title: 'Message not sent', body: why,
    actions: [{ label: 'Show message', run }],
  })
}

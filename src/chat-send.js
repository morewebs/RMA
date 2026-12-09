import { displayWord, isActive } from './status-words.js'

export function composerDelivery(status, pendingQuestion) {
  if (pendingQuestion) return { send: 'dismiss', steer: 'dismiss' }
  const running = ['running', 'waiting'].includes(displayWord(status))
  return running ? { send: 'queue', steer: 'steer' } : { send: 'prompt', steer: 'prompt' }
}

export function chatSendActions(chat, { reachable, hasDraft } = {}) {
  if (reachable && isActive(chat.status)) {
    return { runAction: 'interrupt', showSend: Boolean(hasDraft) }
  }
  return { runAction: null, showSend: true }
}

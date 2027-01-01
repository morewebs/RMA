import { displayWord, isActive } from './status-words.js'

/// What Enter and Ctrl+Enter do with the message. While an App waits for an
/// answer both give it one; a question that takes no text leaves them nothing
/// to do (null), and only "Dismiss and send" closes it. A question the App does
/// not wait for never holds a message back.
export function composerDelivery(status, question = null) {
  if (question?.takesText) return { send: 'answer', queue: 'answer' }
  if (question?.blocking) return { send: null, queue: null }
  const running = ['running', 'waiting'].includes(displayWord(status))
  return running ? { send: 'steer', queue: 'queue' } : { send: 'prompt', queue: 'prompt' }
}

// A fast follow-up can reach dispatch before the first reply updates the status.
export function followUpDelivery(delivery, chosen, behind) {
  const way = chosen === 'queue' ? delivery.queue : delivery.send
  if (behind && way === 'prompt') return chosen === 'queue' ? 'queue' : 'steer'
  return way
}

export function chatSendActions(chat, { reachable, hasDraft } = {}) {
  if (reachable && isActive(chat.status)) {
    return { runAction: 'interrupt', showSend: Boolean(hasDraft) }
  }
  return { runAction: null, showSend: true }
}

import { displayWord, isActive } from './status-words.js'

/// What Enter and Ctrl+Enter do with the message. While an App waits for an
/// answer both give it one; a question that takes no text leaves them nothing
/// to do (null), and only "Dismiss and send" closes it. A question the App does
/// not wait for never holds a message back.
export function composerDelivery(status, question = null) {
  if (question?.takesText) return { send: 'answer', steer: 'answer' }
  if (question?.blocking) return { send: null, steer: null }
  const running = ['running', 'waiting'].includes(displayWord(status))
  return running ? { send: 'queue', steer: 'steer' } : { send: 'prompt', steer: 'prompt' }
}

export function chatSendActions(chat, { reachable, hasDraft } = {}) {
  if (reachable && isActive(chat.status)) {
    return { runAction: 'interrupt', showSend: Boolean(hasDraft) }
  }
  return { runAction: null, showSend: true }
}

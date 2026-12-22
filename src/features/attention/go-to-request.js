// Where "next request" goes: the chat that has waited longest. It never
// answers anything.

export function goToRequest(line) {
  const head = line[0]
  return head ? { chatId: head.chatId, decisionId: head.decisionId } : null
}

const TRIES = 20
const EVERY_MS = 100

/**
 * Put the keyboard on the request's card once the chat has drawn it, and give
 * up quietly after two seconds.
 */
export function focusRequest(decisionId, {
  find = (selector) => document.querySelector(selector),
  setTimer = (fn, ms) => setTimeout(fn, ms),
} = {}) {
  if (!decisionId) return
  const id = String(decisionId).replace(/["\\]/g, '\\$&')
  const look = (left) => {
    const card = find(`[data-decision="${id}"], [data-live-question="${id}"]`)
    const first = card?.querySelector('[data-decision-option], input, textarea')
    if (first) {
      first.focus({ preventScroll: true })
      card.scrollIntoView({ block: 'nearest' })
    } else if (left > 0) setTimer(() => look(left - 1), EVERY_MS)
  }
  look(TRIES)
}

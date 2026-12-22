// The keys of a request card. They act only while the card has the keyboard:
// Y allows once and never picks an "always" option, N denies, a digit picks a
// question's option, Esc puts the request by for later.

import { optionRole } from './roles.js'

const only = (options, role, request) => {
  const found = options.filter((option) => optionRole(option, request) === role)
  return found.length === 1 ? found[0].id : null
}

/** The option id a keydown picks, `'later'`, or null. */
export function cardKey(event, card, { typing = false, armed = true } = {}) {
  if (!armed || typing || event.repeat || event.ctrlKey || event.metaKey || event.altKey) return null
  if (event.key === 'Escape') return 'later'
  const options = card?.options ?? []
  if (card?.kind === 'question') {
    return /^[1-9]$/.test(event.key) ? options[Number(event.key) - 1]?.id ?? null : null
  }
  const letter = event.key?.toLowerCase()
  if (letter === 'y') return only(options, 'allow', card?.request)
  if (letter === 'n') return only(options, 'deny', card?.request)
  return null
}

/** Whether a focused element takes characters, so keys belong to it. */
export function takesText(el) {
  if (!el) return false
  if (el.tagName === 'TEXTAREA' || el.isContentEditable === true) return true
  return el.tagName === 'INPUT' && !['radio', 'checkbox', 'button', 'submit'].includes(el.type)
}

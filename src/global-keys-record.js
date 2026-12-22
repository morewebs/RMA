// What one key press means while a shortcut for any app is being recorded, how
// the keys are written, and the tag for what the shell says about them. Pure.

import { t } from './i18n/index.js'

const MODIFIERS = /^(Shift|Control|Alt|Meta|OS)(Left|Right)?$/
const NAMED = {
  ArrowUp: 'Up', ArrowDown: 'Down', ArrowLeft: 'Left', ArrowRight: 'Right',
  Space: 'Space', Enter: 'Enter', NumpadEnter: 'Enter', Tab: 'Tab', Escape: 'Escape',
  Backspace: 'Backspace', Delete: 'Delete', Insert: 'Insert', Home: 'Home', End: 'End',
  PageUp: 'PageUp', PageDown: 'PageDown', Minus: '-', Equal: '=', Comma: ',', Period: '.',
  Slash: '/', Backslash: '\\', Semicolon: ';', Quote: "'", BracketLeft: '[', BracketRight: ']',
  Backquote: '`',
}

// The physical key, so a saved shortcut survives a change of layout.
function keyName(code) {
  const letter = /^Key([A-Z])$/.exec(code)?.[1] ?? /^(?:Digit|Numpad)(\d)$/.exec(code)?.[1]
  if (letter) return letter
  if (/^F([1-9]|1\d|2[0-4])$/.test(code)) return code
  return NAMED[code] ?? null
}

/**
 * `{ kind: 'pending' | 'cancel' | 'clear' | 'unsupported' | 'needs-modifier' }`,
 * `{ kind: 'types-character', char }`, or `{ kind: 'keys', keys }`.
 */
export function recordPress(event) {
  const code = event.code ?? ''
  if (MODIFIERS.test(code)) return { kind: 'pending' }
  const { ctrlKey, altKey, shiftKey, metaKey } = event
  const bare = !ctrlKey && !altKey && !shiftKey && !metaKey
  if (bare && code === 'Escape') return { kind: 'cancel' }
  if (bare && (code === 'Backspace' || code === 'Delete')) return { kind: 'clear' }
  const key = keyName(code)
  if (!key) return { kind: 'unsupported' }
  if (!ctrlKey && !altKey && !metaKey) return { kind: 'needs-modifier' }
  // Ctrl+Alt is AltGr: a press that printed something is a character the
  // person types, and binding it would take that character away.
  if (ctrlKey && altKey && !metaKey) {
    const printed = event.key === 'Dead' ? '´' : event.key
    if (typeof printed === 'string' && [...printed].length === 1 && !/^[a-z0-9 ]$/i.test(printed)) {
      return { kind: 'types-character', char: printed }
    }
  }
  const held = [ctrlKey && 'Ctrl', altKey && 'Alt', shiftKey && 'Shift', metaKey && 'Win']
  return { kind: 'keys', keys: [...held.filter(Boolean), key].join('+') }
}

const ARROWS = { Up: '↑', Down: '↓', Left: '←', Right: '→' }

export function displayKeys(keys) {
  return keys ? keys.split('+').map((part) => ARROWS[part] ?? (part === 'Super' ? 'Win' : part)).join('+') : ''
}

/** The tag beside an action, from the shell's status word, or null for none. */
export function shortcutTag(status, { action = '' } = {}) {
  if (status === 'os-refused') return t('Taken by another app')
  if (status === 'duplicate') return t('Used twice')
  if (status === 'invalid') return t('Not a valid shortcut')
  if (status === 'reserved') return t('Not available here')
  if (status === 'in-app') return action ? t('Used in RMA: {action}', { action }) : t('Used in RMA')
  return null
}

export const recordNotice = (kind) => {
  if (kind === 'needs-modifier') return t('Add Ctrl, Alt or Win to the key.')
  if (kind === 'unsupported') return t("That key can't be a shortcut.")
  return null
}

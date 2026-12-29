// What a key is to a program in a terminal.

const ARROWS = { ArrowUp: 'A', ArrowDown: 'B', ArrowRight: 'C', ArrowLeft: 'D', Home: 'H', End: 'F' }
const NAMED = { Escape: '\x1b', Tab: '\t', Enter: '\r', Backspace: '\x7f', Delete: '\x1b[3~', PageUp: '\x1b[5~', PageDown: '\x1b[6~' }

/** Ctrl with a letter or sign, or null where there is no such key. */
export function withCtrl(letter) {
  if (letter === ' ' || letter === '2') return '\x00'
  if (letter === '?') return '\x7f'
  const code = letter.toUpperCase().charCodeAt(0)
  return letter.length === 1 && code >= 0x40 && code <= 0x5f ? String.fromCharCode(code - 0x40) : null
}

/** `app`: the program asked for its own arrow keys, as editors do. */
export function keyWord(key, { ctrl = false, shift = false, app = false } = {}) {
  if (ARROWS[key]) {
    if (ctrl || shift) return `\x1b[1;${1 + (shift ? 1 : 0) + (ctrl ? 4 : 0)}${ARROWS[key]}`
    return `\x1b${app ? 'O' : '['}${ARROWS[key]}`
  }
  if (key === 'Tab' && shift) return '\x1b[Z'
  return NAMED[key] ?? (ctrl ? withCtrl(key) : null)
}

const DELETE = '\x7f'
// A phone's keyboard means well. A shell wants what was pressed.
const PLAIN = { '\u2018': "'", '\u2019': "'", '\u201c': '"', '\u201d': '"', '\u2026': '...', '\u2013': '--', '\u2014': '--', '\u00a0': ' ', '\n': '\r' }
const plain = (text) => text.replace(/[\u2018\u2019\u201c\u201d\u2026\u2013\u2014\u00a0\n]/g, (sign) => PLAIN[sign])

/**
 * What was typed, told from a field before and after: phone keyboards replace
 * whole words instead of pressing keys.
 */
export function typedBetween(before, after) {
  // Two spaces made into a full stop, and two dashes into one long one.
  if (before.endsWith(' ') && after === `${before.slice(0, -1)}. `) return ' '
  if (before.endsWith('-') && /^[\u2013\u2014]$/.test(after.slice(before.length - 1)) && after.startsWith(before.slice(0, -1))) return '-'
  const old = [...before]
  const now = [...after]
  let same = 0
  while (same < old.length && same < now.length && old[same] === now[same]) same += 1
  return DELETE.repeat(old.length - same) + plain(now.slice(same).join(''))
}

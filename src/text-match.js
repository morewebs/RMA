// What counts as the same word in a search, how well a text matches, and the
// piece of it to show. The daemon has the same rules for the messages it
// searches (daemon/crates/openremote-daemon/src/chat_search/words.rs).

// Marks that change how a word is drawn or read aloud, never which word it
// is: accents, Hebrew and Arabic vowel marks, the Arabic stretch, joiners,
// direction marks and variation selectors.
const MARKS = [
  [0xad, 0xad], [0x300, 0x36f], [0x591, 0x5bd], [0x5bf, 0x5bf], [0x5c1, 0x5c2], [0x5c4, 0x5c5], [0x5c7, 0x5c7],
  [0x610, 0x61a], [0x61c, 0x61c], [0x640, 0x640], [0x64b, 0x65f], [0x670, 0x670], [0x6d6, 0x6dc], [0x6df, 0x6e4],
  [0x6e7, 0x6e8], [0x6ea, 0x6ed], [0x200b, 0x200f], [0x202a, 0x202e], [0x2060, 0x2069], [0xfe00, 0xfe0f], [0xfeff, 0xfeff],
]
const isMark = (code) => MARKS.some(([from, to]) => code >= from && code <= to)

// Letters that stand for the same one: Arabic yeh and kaf are the Persian
// ones, and a few Latin letters have no accent to take off.
const SAME = {
  'ي': 'ی', 'ى': 'ی', 'ك': 'ک', 'ڪ': 'ک', 'ٱ': 'ا', 'ە': 'ه',
  'ß': 'ss', 'æ': 'ae', 'œ': 'oe', 'ø': 'o', 'đ': 'd', 'ħ': 'h', 'ł': 'l', 'ı': 'i',
}
const DIGIT = /[٠-٩۰-۹]/

function foldChar(char) {
  if (char < '\u0080') return char.toLowerCase()
  // A Korean syllable is one letter, not three.
  if (char >= '\uac00' && char <= '\ud7a3') return char
  let out = ''
  for (const part of char.toLowerCase().normalize('NFD')) {
    const code = part.codePointAt(0)
    if (isMark(code)) continue
    out += DIGIT.test(part) ? String(code & 0xf) : SAME[part] ?? part
  }
  return out
}

/** Text as it is compared. */
export function fold(text) {
  const value = String(text ?? '')
  // eslint-disable-next-line no-control-regex
  if (/^[\x00-\x7f]*$/.test(value)) return value.toLowerCase()
  let out = ''
  for (const char of value) out += foldChar(char)
  return out
}

/** A message as a person reads it on one line. */
export const plainLine = (text) => String(text ?? '').replace(/\*\*|`/g, '').replace(/\s+/g, ' ').trim()

const LETTER = /[\p{L}\p{N}]/u
const before = (text, at) => (at > 0 ? String.fromCodePoint(text.codePointAt(at - (/[\udc00-\udfff]/.test(text[at - 1]) && at > 1 ? 2 : 1))) : '')
const after = (text, at) => (at < text.length ? String.fromCodePoint(text.codePointAt(at)) : '')

// How a match sits among the letters around it, the best first.
const WHOLE = 0
const START = 1
const INSIDE = 2

/** The best place `word` stands in folded text, the first of equals, or null. */
export function bestFit(text, word) {
  let best = null
  for (let at = text.indexOf(word); at >= 0; at = text.indexOf(word, at + word.length)) {
    const fit = LETTER.test(before(text, at)) ? INSIDE : LETTER.test(after(text, at + word.length)) ? START : WHOLE
    if (fit === WHOLE) return { fit, at }
    if (!best || fit < best.fit) best = { fit, at }
  }
  return best
}

/** What somebody typed, or null when it is shorter than `least` letters. */
export function wanted(typed, least = 1) {
  const phrase = fold(plainLine(String(typed ?? '').slice(0, 200))).trim()
  if ([...phrase].length < least) return null
  return { phrase, words: [...new Set(phrase.split(/\s+/))].slice(0, 12) }
}

/**
 * How well folded text matches, 0 the best: the words as typed standing on
 * their own, then starting a word, then every word starting one, then the
 * words as typed inside another word, then every word anywhere. Null when a
 * word is missing: letters that only follow each other are no match.
 */
export function rankText(query, folded) {
  const typed = bestFit(folded, query.phrase)
  if (typed && typed.fit !== INSIDE) return typed.fit
  if (query.words.length < 2) return typed ? 3 : null
  let worst = WHOLE
  for (const word of query.words) {
    const found = bestFit(folded, word)
    if (!found) return null
    worst = Math.max(worst, found.fit)
  }
  return worst !== INSIDE ? 2 : typed ? 3 : 4
}

// What a match in a row is worth: its name before the other words it goes by,
// those before its description, and within each the whole of it, then a word in
// it, then the start of a word, then the inside of one. The gaps are wider
// than what a place in a long text takes off.
const NAME = { all: 6000, fits: [4300, 4000, 2000], words: 3500 }
const ALIAS = { all: 3000, fits: [2900, 2700, 1200], words: 2600 }
const DETAIL = { all: 1100, fits: [1050, 1000, 400], words: 900 }
/// Its words are in different places of the row.
const ACROSS = [2400, 2400, 800]

function scoreField(query, folded, worth) {
  if (folded === query.phrase) return worth.all
  const found = bestFit(folded, query.phrase)
  const far = found ? Math.min(found.at, 99) + Math.min(folded.length, 500) / 10 : 0
  if (found && found.fit !== INSIDE) return worth.fits[found.fit] - far
  if (query.words.length > 1 && query.words.every((word) => (bestFit(folded, word)?.fit ?? INSIDE) !== INSIDE)) return worth.words
  return found ? worth.fits[INSIDE] - far : -Infinity
}

/** How well a row with a name, other words and descriptions matches: more is better, null is no match. */
export function scoreRow(query, name, aliases = [], details = []) {
  const fields = [[name, NAME], ...aliases.map((text) => [text, ALIAS]), ...details.map((text) => [text, DETAIL])]
    .filter(([text]) => text)
    .map(([text, worth]) => [fold(plainLine(text)), worth])
  let score = Math.max(-Infinity, ...fields.map(([text, worth]) => scoreField(query, text, worth)))
  if (query.words.length > 1) {
    const fits = query.words.map((word) => Math.min(...fields.map(([text]) => bestFit(text, word)?.fit ?? 9)))
    const base = ACROSS[Math.max(...fits)]
    if (base) {
      // Among these, the row with a word for its name comes first.
      const each = query.words.map((word) => Math.max(...fields.map(([text, worth]) => scoreField({ phrase: word, words: [word] }, text, worth))))
      score = Math.max(score, base + each.reduce((sum, one) => sum + one, 0) / each.length / 100)
    }
  }
  return score === -Infinity ? null : score
}

const BEFORE = 40
const SHOWN = 180

/** The words around the best match, plain and matched pieces in turn, the first one plain. */
export function excerptOf(query, text) {
  let folded = ''
  const from = []
  let at = 0
  for (const char of text) {
    const put = foldChar(char)
    for (let i = 0; i < put.length; i += 1) from.push(at)
    folded += put
    at += char.length
  }
  from.push(text.length)
  const phrase = bestFit(folded, query.phrase)
  const typed = phrase && (phrase.fit !== INSIDE || query.words.length < 2)
  const looked = typed ? [query.phrase] : query.words
  const first = looked.map((word) => bestFit(folded, word)).filter(Boolean).sort((a, b) => a.fit - b.fit || a.at - b.at)[0]
  const hit = first ? from[first.at] : 0
  let start = 0
  if (hit > BEFORE) {
    const space = text.slice(hit - BEFORE - 1, hit).indexOf(' ')
    start = space < 0 ? hit - BEFORE - 1 : hit - BEFORE + space
  }
  if (/[\udc00-\udfff]/.test(text[start] ?? '')) start += 1
  let end = text.length
  if (end > start + SHOWN) {
    const space = text.slice(start + SHOWN - BEFORE, start + SHOWN).lastIndexOf(' ')
    end = space < 0 ? start + SHOWN : start + SHOWN - BEFORE + space
    if (/[\udc00-\udfff]/.test(text[end] ?? '')) end += 1
  }
  const marks = []
  for (const word of looked) {
    for (let i = folded.indexOf(word); i >= 0 && from[i] < end; i = folded.indexOf(word, i + word.length)) {
      let to = from[i + word.length]
      if (to === from[i + word.length - 1]) to += after(text, to).length
      if (from[i] >= start) marks.push([from[i], Math.min(to, end)])
    }
  }
  marks.sort((a, b) => a[0] - b[0] || a[1] - b[1])
  const pieces = []
  let plain = start > 0 ? '…' : ''
  let done = start
  for (const [a, b] of marks) {
    const begin = Math.max(a, done)
    if (b <= begin) continue
    if (begin === done && pieces.length) pieces[pieces.length - 1] += text.slice(begin, b)
    else {
      pieces.push(plain + text.slice(done, begin), text.slice(begin, b))
      plain = ''
    }
    done = b
  }
  pieces.push(plain + text.slice(done, end) + (end < text.length ? '…' : ''))
  return pieces
}

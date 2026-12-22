// How text is compared when a person searches: case and accents do not matter,
// so "turkce" finds "Türkçe". Adapted from Coucou's search normalisation (MIT,
// see THIRD-PARTY_NOTICES.md).

const MARKS = /[\u0300-\u036f]/g
const ASCII = /^[\x00-\x7f]*$/

const fold = (value) => (ASCII.test(value) ? value : value.normalize('NFD').replace(MARKS, '')).toLowerCase()

export const normalizeSearch = (value) => fold(String(value ?? '')).trim()

// The first place `needle` (already normalised) appears in `text`, as
// { start, end } in the original text, or null. For callers that cut a snippet
// out of what was written rather than out of the folded copy.
export function findFolded(text, needle) {
  if (!needle) return null
  if (ASCII.test(text)) {
    const at = text.toLowerCase().indexOf(needle)
    return at < 0 ? null : { start: at, end: at + needle.length }
  }
  // Most messages do not match, and that is cheap to tell.
  if (!fold(text).includes(needle)) return null
  let folded = ''
  const from = []
  let index = 0
  for (const character of text) {
    const part = fold(character)
    for (let i = 0; i < part.length; i++) from.push([index, index + character.length])
    folded += part
    index += character.length
  }
  const at = folded.indexOf(needle)
  if (at < 0) return null
  return { start: from[at][0], end: from[at + needle.length - 1][1] }
}

// The last thing an App said, cut down to the one line a list row can hold:
// the first paragraph, without its markdown marks.

export const ONE_LINE_MAX = 200

const RULE = /^\s*(?:-{3,}|\*{3,}|_{3,})\s*$/
const MARKER = /^\s*(?:[-*\u2022]|1\.)\s+/

const graphemes = typeof Intl !== 'undefined' && Intl.Segmenter ? new Intl.Segmenter() : null
// Cut on whole characters as a reader sees them, so an emoji is never halved.
export function clipGraphemes(text, max) {
  const parts = graphemes ? [...graphemes.segment(text)].map((each) => each.segment) : Array.from(text)
  return parts.length <= max ? text : parts.slice(0, max).join('')
}

export function toOneLine(text, max = ONE_LINE_MAX) {
  if (typeof text !== 'string') return ''
  const lines = []
  for (const line of text.replace(/\r\n?/g, '\n').split('\n')) {
    const ends = !line.trim() || RULE.test(line) || line.trimStart().startsWith('|')
    if (ends) {
      if (lines.length) break
      continue
    }
    const plain = line.replace(/\*\*|__|`/g, '').replace(/^\s*#+\s*/, '').replace(MARKER, '')
    if (plain.trim()) lines.push(plain)
  }
  return clipGraphemes(lines.join(' ').replace(/\s+/g, ' ').trim(), max)
}

// A live block can end inside a group, environment or command. Offer
// KaTeX temporary, balanced previews without changing the transcript.
// Match only structural tokens; KaTeX still owns the actual TeX grammar.
const STRUCTURE = /\\(?<env>begin|end)\s*\{(?<name>[a-zA-Z*]+)\}|\\(?:begin|end)\s*\{[a-zA-Z*]*$|\\(?<fence>left|right)(?![a-zA-Z])\s*(?:\\[a-zA-Z]+|\\[^\r\n]|[^\\\s])|\\sqrt\s*\[|\\[a-zA-Z]+|\\[^\r\n]|\\$|%[^\r\n]*|[{}\]]/g
const MAX_PREVIEW_LENGTH = 8_000
const MAX_PREVIEW_DEPTH = 40

export function* streamingMathCandidates(tex) {
  if (tex.length > MAX_PREVIEW_LENGTH) return
  // The first $ on a closing line might arrive in a token of its own.
  const source = tex.replace(/(?:^|\n)[ \t]*\$[ \t\r]*$/, '').trimEnd()
  if (!source) return
  if (source !== tex) yield source

  const closing = []
  let tail
  for (const match of source.matchAll(STRUCTURE)) {
    tail = match
    const [token] = match
    const { env, name, fence } = match.groups
    if (env === 'begin') {
      closing.push(`\n\\end{${name}}`)
    } else if (env === 'end') {
      if (closing.pop() !== `\n\\end{${name}}`) return
    } else if (fence === 'left') {
      closing.push('\\right.')
    } else if (fence === 'right') {
      if (closing.pop() !== '\\right.') return
    } else if (token === '{') {
      closing.push('}')
    } else if (token === '}') {
      if (closing.pop() !== '}') return
    } else if (token.endsWith('[') && token.startsWith('\\sqrt')) {
      closing.push(']')
    } else if (token === ']' && closing.at(-1) === ']') {
      closing.pop()
    }
    if (closing.length > MAX_PREVIEW_DEPTH) return
  }
  closing.reverse()
  const suffix = closing.join('')
  const atTail = tail && tail.index + tail[0].length === source.length
  const base = atTail && tail[0].startsWith('%') ? source + '\n' : source
  if (suffix || base !== source) yield base + suffix

  // Fill a pending argument with an empty group, never a guessed value.
  // A second empty group handles a fraction whose arguments have yet to start.
  yield base + '{}' + suffix
  yield base + '{}{}' + suffix
  // An open numerator or root index must close before the next argument.
  if (closing[0] === '}' || closing[0] === ']') {
    const afterNext = closing.slice(1).join('')
    yield base + closing[0] + '{}' + afterNext
    yield base + '{}' + closing[0] + '{}' + afterNext
  }

  // A control word at the very end may not have finished arriving. Keep
  // the preceding math readable until the full command can be rendered.
  if (atTail && /^\\(?:[a-zA-Z]*(?:\s*\{[a-zA-Z*]*)?)$/.test(tail[0])) {
    const before = source.slice(0, tail.index).trimEnd()
    if (before) yield before + suffix
  }
}

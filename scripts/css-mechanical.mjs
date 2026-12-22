// The mechanical stylesheet rewrites the console's languages need, so a sheet
// written without them in mind can be brought over in one run:
//
// Letter spacing becomes a token, and left and right become start and end, so a
// right-to-left page mirrors. A declaration that means the physical side keeps
// it with `/* physical: <reason> */` on its line.
//
//   node scripts/css-mechanical.mjs            rewrite every sheet under src/
//   node scripts/css-mechanical.mjs --check    list the sheets that would change
//
// Running it twice changes nothing.

import { readFileSync, readdirSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'

export const TRACKING = Object.freeze({
  '-0.035em': 'tightest',
  '-0.034em': 'title',
  '-0.032em': 'heading',
  '-0.03em': 'headline',
  '-0.025em': 'display',
  '-0.02em': 'tight',
  '-0.015em': 'close',
  '-0.01em': 'snug',
  '-0.005em': 'slight',
  '0.01em': 'loose',
  '0.02em': 'wide',
  '0.04em': 'wider',
})

// Sheets on the page before base.css has loaded keep the value as a fallback.
const EARLY = /(^|\/)workspace-boot\.css$/

export function tokenizeTracking(css, file = '') {
  return css.replace(/(letter-spacing:\s*)(-?)(\d*\.\d+)em/g, (match, property, sign, digits) => {
    const value = `${sign}${Number(digits)}em`
    const name = TRACKING[value]
    if (!name) return match
    return `${property}var(--tracking-${name}${EARLY.test(file) ? `, ${value}` : ''})`
  })
}

const SRC = fileURLToPath(new URL('../src/', import.meta.url))

export function sheets(dir = SRC) {
  return readdirSync(dir, { recursive: true })
    .map((file) => file.replaceAll('\\', '/'))
    .filter((file) => file.endsWith('.css'))
}

const RENAMED = {
  'margin-left': 'margin-inline-start',
  'margin-right': 'margin-inline-end',
  'padding-left': 'padding-inline-start',
  'padding-right': 'padding-inline-end',
  'scroll-margin-left': 'scroll-margin-inline-start',
  'scroll-margin-right': 'scroll-margin-inline-end',
  'scroll-padding-left': 'scroll-padding-inline-start',
  'scroll-padding-right': 'scroll-padding-inline-end',
  'border-left': 'border-inline-start',
  'border-right': 'border-inline-end',
  'border-left-color': 'border-inline-start-color',
  'border-right-color': 'border-inline-end-color',
  'border-left-width': 'border-inline-start-width',
  'border-right-width': 'border-inline-end-width',
  'border-left-style': 'border-inline-start-style',
  'border-right-style': 'border-inline-end-style',
  'border-top-left-radius': 'border-start-start-radius',
  'border-top-right-radius': 'border-start-end-radius',
  'border-bottom-left-radius': 'border-end-start-radius',
  'border-bottom-right-radius': 'border-end-end-radius',
  left: 'inset-inline-start',
  right: 'inset-inline-end',
}
const SIDES = { left: 'start', right: 'end' }
const INLINE_SIDES = { 'inline-start': 'left', 'inline-end': 'right' }

// Splits a value on the spaces that are not inside brackets.
function parts(value) {
  const out = []
  let depth = 0
  let word = ''
  for (const character of value) {
    if (character === '(') depth++
    else if (character === ')') depth--
    if (!depth && /\s/.test(character)) {
      if (word) out.push(word)
      word = ''
    } else word += character
  }
  if (word) out.push(word)
  return out
}

// The declarations that replace one, as [property, value] pairs, or null.
function logical(property, value, rule) {
  // The safe areas and centring by half the width are physical by nature.
  if (/safe-area-inset-(left|right)/.test(value)) return null
  if (property === 'left' && value === '50%' && /translate(X)?\(\s*-50%/.test(rule)) return null
  if (Object.hasOwn(RENAMED, property)) return [[RENAMED[property], value]]
  if (property === 'text-align') return SIDES[value] ? [[property, SIDES[value]]] : null
  if (property === 'float' || property === 'clear') return SIDES[value] ? [[property, `inline-${SIDES[value]}`]] : null
  if (property === 'transition' || property === 'transition-property' || property === 'will-change') {
    const next = value.replace(/(?<![\w-])(margin|padding)-(left|right)(?![\w-])/g, (_, box, side) => `${box}-inline-${SIDES[side]}`)
    return next === value ? null : [[property, next]]
  }
  const list = parts(value)
  if (property === 'border-radius') {
    if (value.includes('/') || list.length < 2) return null
    const [topLeft, topRight, bottomRight = topLeft, bottomLeft = topRight] = list
    if (topLeft === topRight && bottomLeft === bottomRight) return null
    return [
      ['border-start-start-radius', topLeft],
      ['border-start-end-radius', topRight],
      ['border-end-end-radius', bottomRight],
      ['border-end-start-radius', bottomLeft],
    ]
  }
  // margin, padding and inset: only a different left and right needs saying.
  if (list.length !== 4 || list[1] === list[3]) return null
  const [top, right, bottom, left] = list
  const pair = (a, b) => (a === b ? a : `${a} ${b}`)
  return [[`${property}-block`, pair(top, bottom)], [`${property}-inline`, pair(left, right)]]
}

const DECLARED = [
  ...Object.keys(RENAMED), 'text-align', 'float', 'clear', 'margin', 'padding', 'inset', 'border-radius',
  'transition', 'transition-property', 'will-change',
].sort((a, b) => b.length - a.length).join('|')

export function toLogical(css) {
  // Comments are blanked, not removed, so positions still line up.
  const code = css.replace(/\/\*[\s\S]*?\*\//g, (comment) => comment.replace(/[^\r\n]/g, ' '))
  const declaration = new RegExp(String.raw`(?<=(?:^|[;{])\s*)(${DECLARED})(\s*:\s*)([^;{}]*?)(\s*!important)?(?=\s*(?:[;}]|$))`, 'gm')
  let out = ''
  let from = 0
  for (const found of code.matchAll(declaration)) {
    const [, property, colon, , important = ''] = found
    const start = found.index
    const end = start + found[0].length
    const lineStart = css.lastIndexOf('\n', start) + 1
    const lineEnd = css.indexOf('\n', start)
    if (css.slice(lineStart, lineEnd < 0 ? css.length : lineEnd).includes('physical:')) continue
    const value = css.slice(start + property.length + colon.length, end - important.length)
    const rule = code.slice(code.lastIndexOf('{', start) + 1, code.indexOf('}', start))
    const next = logical(property, value, rule)
    if (!next) continue
    const indent = css.slice(lineStart, start)
    const join = /^\s*$/.test(indent) ? `;${css.includes('\r\n') ? '\r\n' : '\n'}${indent}` : '; '
    out += css.slice(from, start) + next.map(([p, v]) => `${p}${colon}${v}${important}`).join(join)
    from = end
  }
  return out + css.slice(from)
}

export const rewrite = (css, file) => toLogical(tokenizeTracking(css, file))

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  const check = process.argv.includes('--check')
  const changed = []
  for (const file of sheets()) {
    const path = join(SRC, file)
    const before = readFileSync(path, 'utf8')
    const after = rewrite(before, file)
    if (after === before) continue
    changed.push(file)
    if (!check) writeFileSync(path, after)
  }
  console.log(changed.length ? changed.join('\n') : 'nothing to change')
  if (check && changed.length) process.exit(1)
}

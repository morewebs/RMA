// The mechanical stylesheet rewrites the console's languages need, so a sheet
// written without them in mind can be brought over in one run:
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

export const rewrite = (css, file) => tokenizeTracking(css, file)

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

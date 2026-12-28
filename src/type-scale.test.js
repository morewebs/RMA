import test from 'node:test'
import assert from 'node:assert/strict'
import { readdirSync, readFileSync } from 'node:fs'
import { join } from 'node:path'

const root = import.meta.dirname
const sheets = readdirSync(root, { recursive: true })
  .filter((file) => file.endsWith('.css'))
  .map((file) => [file.replaceAll('\\', '/'), readFileSync(join(root, file), 'utf8')])

// 8px and 10px are the counters inside a fixed 11px or 15px dot.
const SIZES = new Set(['8', '10', '11', '12', '13', '14', '15', '16', '20', '24', '28', '32'])
// The Inter files RMA ships. A weight between them is drawn as the next one up.
const WEIGHTS = new Set(['400', '500', '600'])

function strays(pattern, allowed) {
  return sheets.flatMap(([file, css]) => [...css.matchAll(pattern)]
    .filter((match) => !allowed.has(match[1]))
    .map((match) => `${file}: ${match[0]}`))
}

test('every text size is on the scale', () => {
  assert.deepEqual(strays(/\bfont(?:-size)?: (?:italic )?(?:\d{3} )?([\d.]+)px/g, SIZES), [])
})

test('every weight is one RMA ships', () => {
  assert.deepEqual(strays(/\bfont(?:-weight)?: (?:italic )?(\d{3})\b(?!px)/g, WEIGHTS), [])
})

import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'
import { ISLAND_PALETTE, defaultColour, normalizeHex, parseSlotColours, slotColour, withSlotColour } from './colours.js'

test('hex is stored upper case, with or without the hash', () => {
  assert.equal(normalizeHex('#ff8585'), '#FF8585')
  assert.equal(normalizeHex('65cf9c'), '#65CF9C')
  assert.equal(normalizeHex('#fff'), null)
  assert.equal(normalizeHex(7), null)
})

test('bad entries are dropped and ids this build does not know are kept', () => {
  assert.deepEqual(parseSlotColours({ 'app:later': '#8ebfff', 'app:codex': 'red', 'app:pi': 3 }), { 'app:later': '#8EBFFF' })
  assert.deepEqual(parseSlotColours([1]), {})
})

test('only changes are stored: the default colour or nothing clears the entry', () => {
  const stored = withSlotColour({}, 'app:claude', '#ff8585')
  assert.equal(slotColour('app:claude', stored), '#FF8585')
  assert.deepEqual(withSlotColour(stored, 'app:claude', defaultColour('app:claude')), {})
  assert.deepEqual(withSlotColour(stored, 'app:claude', null), {})
  assert.equal(slotColour('app:claude', {}), defaultColour('app:claude'))
})

test('ten colours, each at least 3:1 on the island and on the canvas', () => {
  assert.equal(new Set(ISLAND_PALETTE).size, 10)
  // The island is dark in every appearance, so its colours answer to the dark roles.
  const [dark] = readFileSync(new URL('../../palette.css', import.meta.url), 'utf8').split(':root[data-theme="light"]')
  const light = (hex) => {
    const [r, g, b] = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255)
      .map((c) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4))
    return 0.2126 * r + 0.7152 * g + 0.0722 * b
  }
  for (const surface of ['rail', 'canvas']) {
    const back = dark.match(new RegExp(`--surface-${surface}: (#[0-9a-fA-F]{6})`))[1]
    for (const colour of ISLAND_PALETTE) assert.ok((light(colour) + 0.05) / (light(back) + 0.05) >= 3, `${colour} on ${surface}`)
  }
})

test('a damaged stored colour reads as the default', () => {
  assert.equal(slotColour('app:claude', { 'app:claude': 'url(#x)' }), defaultColour('app:claude'))
  assert.equal(slotColour('app:claude', { 'app:claude': 'ff8585' }), '#FF8585')
})

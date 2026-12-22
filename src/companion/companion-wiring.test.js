// What only the source can show: where the companion's surfaces are left out.
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'

const read = (path) => readFileSync(new URL(path, import.meta.url), 'utf8')

test('a phone gets neither living headers nor a Studio: it has no switch for them', () => {
  assert.match(read('./PageBand.jsx'), /headers && !isMobile \?/)
  assert.match(read('../features/studio/View.jsx'), /if \(isMobile\)/)
})

test('a look tried on or chosen in the grid appears without a drop-in', () => {
  assert.match(read('../features/companion/Settings.jsx'), /<CompanionSlot[^>]*animateLook=\{false\}/)
  assert.match(read('./CompanionSlot.jsx'), /engine\.setLook\(look, animateLook\)/)
})

test('choosing the look already worn does nothing', () => {
  assert.match(read('../features/companion/Settings.jsx'), /if \(value === choice\) return/)
})

test('the update tint follows the answer about looking', () => {
  // The answer about looking travels inside the updater's state.
  assert.match(read('./CompanionSlot.jsx'), /updateInputs\(update\)/)
})

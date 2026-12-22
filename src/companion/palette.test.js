import assert from 'node:assert/strict'
import { readdirSync, readFileSync } from 'node:fs'
import test from 'node:test'
import { createPalette, FALLBACK, glowAlpha, parseColor, STATE_COLORS } from './palette.js'
import { STATE_IDS } from './states.js'

test('every state has a colour or keeps the mark', () => {
  const palette = createPalette()
  for (const id of STATE_IDS) {
    assert.ok(id in STATE_COLORS, id)
    if (id !== 'idle') assert.equal(palette.state(id).length, 3, id)
  }
  assert.equal(palette.state('idle'), null)
  assert.deepEqual([glowAlpha('idle'), glowAlpha('dizzy'), glowAlpha('failed')], [0.15, 0, 0.65])
})

test('the fallback table matches the tokens', () => {
  const css = readFileSync(new URL('../base.css', import.meta.url), 'utf8')
  for (const [name, value] of Object.entries(FALLBACK)) {
    const declared = new RegExp(`\\n\\s*${name}:\\s*([^;]+);`).exec(css)?.[1]
    assert.equal(declared, value, name)
  }
  assert.deepEqual(parseColor('#fff'), [255, 255, 255])
})

test('no colour literal outside the fallback table', () => {
  const dir = new URL('./', import.meta.url)
  for (const name of readdirSync(dir)) {
    if (!/\.jsx?$/.test(name) || name.endsWith('.test.js') || name === 'palette.js') continue
    assert.doesNotMatch(readFileSync(new URL(name, dir), 'utf8'), /#[0-9a-f]{6}\b/i, name)
  }
})

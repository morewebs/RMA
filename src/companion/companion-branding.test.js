// The companion is RMA's own: nothing under these folders may carry another
// product's names, and its motion answers to both switches.
import assert from 'node:assert/strict'
import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs'
import test from 'node:test'

const SRC = new URL('../', import.meta.url)
const FOLDERS = ['companion/', 'features/studio/', 'features/companion/']

function files(folder) {
  const url = new URL(folder, SRC)
  if (!existsSync(url)) return []
  return readdirSync(url).flatMap((name) => (statSync(new URL(name, url)).isDirectory()
    ? files(`${folder}${name}/`)
    : [`${folder}${name}`]))
}

test('no borrowed names and no em dash', () => {
  for (const file of FOLDERS.flatMap(files)) {
    if (file.endsWith('companion-branding.test.js')) continue
    const text = readFileSync(new URL(file, SRC), 'utf8')
    assert.doesNotMatch(text, /coucou|mochi|notch ?buddy/i, file)
    assert.equal(text.includes('\u2014'), false, file)
  }
})

test('the canvas honours both reduced-motion switches', () => {
  const canvas = readFileSync(new URL('CompanionCanvas.jsx', import.meta.url), 'utf8')
  assert.match(canvas, /watchReducedMotion/)
  const motion = readFileSync(new URL('motion.js', import.meta.url), 'utf8')
  assert.match(motion, /data-reduce-motion/)
  assert.match(motion, /prefers-reduced-motion/)
})

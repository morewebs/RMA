// Scripts Inter does not cover, and the scripts letter spacing damages.

import assert from 'node:assert/strict'
import { readFileSync, readdirSync } from 'node:fs'
import test from 'node:test'

import { SCRIPT_FONTS } from './index.js'

const root = new URL('../', import.meta.url)
const base = readFileSync(new URL('base.css', root), 'utf8')
const sheets = readdirSync(root, { recursive: true })
  .map((file) => file.replaceAll('\\', '/'))
  .filter((file) => file.endsWith('.css'))

const rules = (css) => [...css.matchAll(/([^{}]+)\{([^{}]*)\}/g)].map(([, selector, body]) => ({ selector, body }))
const under = (code) => rules(base).filter((r) => r.selector.includes(`:root:lang(${code})`)).map((r) => r.body).join('\n')

test('each script Inter lacks names its fonts, which canvas text also knows', () => {
  assert.match(base, /--font-sans: 'Inter', var\(--font-script\), -apple-system/)
  for (const code of ['zh-Hans', 'zh-Hant', 'hi', 'ar', 'bn', 'th', 'ko', 'ja']) {
    const families = under(code).match(/--font-script: ([^;]+);/)?.[1]
    assert.ok(families, code)
    for (const family of families.split(', ')) assert.ok(SCRIPT_FONTS.includes(family), `${code}: ${family}`)
  }
})

test('letter spacing is off where it breaks the script', () => {
  const tokens = [...new Set([...base.matchAll(/(--tracking-[a-z]+):/g)].map((m) => m[1]))]
  assert.ok(tokens.length >= 5)
  for (const code of ['ar', 'hi', 'bn', 'th', 'zh-Hans', 'zh-Hant', 'ja', 'ko']) {
    for (const token of tokens) assert.match(under(code), new RegExp(`${token}: 0;`), `${code} ${token}`)
  }
})

test('tall scripts get more leading', () => {
  for (const code of ['th', 'hi', 'bn', 'ar']) assert.match(under(code), /--leading-ui: /, code)
})

test('letter spacing comes only from tokens (node scripts/css-mechanical.mjs rewrites it)', () => {
  const raw = []
  for (const file of sheets) {
    for (const [line] of readFileSync(new URL(file, root), 'utf8').matchAll(/letter-spacing:[^;}\n]*/g)) {
      if (!/letter-spacing:\s*(0|normal|inherit|var\(--tracking-[a-z]+(, -?[\d.]+em)?\))\s*$/.test(line)) raw.push(`${file}: ${line}`)
    }
  }
  assert.deepEqual(raw, [])
})

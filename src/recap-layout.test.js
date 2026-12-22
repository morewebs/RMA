import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'

// `.panel` lays its children out with align-items: flex-start, and a size
// container cannot take its width from its contents. Without a width of its
// own the section resolves to zero and every label wraps over its neighbour.
test('the Week in review section states its own width', () => {
  const css = readFileSync(new URL('./features/recap/recap.css', import.meta.url), 'utf8')
  const rule = /^\.wr-recap \{[^}]*\}/m.exec(css)[0]
  assert.match(rule, /container-type: inline-size;/)
  assert.match(rule, /^\s*inline-size: 100%;/m)
})

// A placeholder only reserves the right height if it holds the same two lines
// as a real entry, and a real entry stays two lines only if neither wraps.
test('a reserved recap entry is as tall as a filled one', () => {
  const view = readFileSync(new URL('./features/recap/WeekReview.jsx', import.meta.url), 'utf8')
  assert.match(view, /wr-space[\s\S]{0,120}<dt>\{BLANK\}<\/dt>\s*<dd>\{BLANK\}<\/dd>/)
  const css = readFileSync(new URL('./features/recap/recap.css', import.meta.url), 'utf8')
  assert.match(/\.wr-entry dt,\s*\.wr-entry dd \{[^}]*\}/.exec(css)?.[0] ?? '', /white-space: nowrap;/)
})

// The type tokens hold size and line height only. A `font` shorthand without a
// family is invalid, so the browser drops it and the text inherits 16px.
test('every recap font shorthand names a family', () => {
  const css = readFileSync(new URL('./features/recap/recap.css', import.meta.url), 'utf8')
  const shorthands = css.match(/\bfont: [^;]+;/g) ?? []
  assert.ok(shorthands.length > 0)
  for (const rule of shorthands) assert.match(rule, /var\(--font-sans\);$/)
})

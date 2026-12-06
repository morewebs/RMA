// Wiring checks for inline diff line annotations inside ChangesModal.

import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'

const source = (file) => readFileSync(new URL(`./${file}`, import.meta.url), 'utf8')

test('ChangesModal wires inline line annotations, Edit/Delete, Esc cancel, and batch delivery', () => {
  const modal = source('ChangesModal.jsx')
  assert.match(modal, /from '\.\/diff-annotations\.js'/)
  assert.match(modal, /numberDiffRows\(shown\)/)
  assert.match(modal, /className="chg-gutter-add"/)
  assert.match(modal, /annotationsForRow\(annotations, fileKey, partIndex, leftLine, rightLine\)/)
  assert.match(modal, /formatAnnotationsMarkdown\(next\)/)
  assert.match(modal, /deliverAnnotationsToChat\(chat\.id, markdown,/)
  assert.match(modal, /className="chg-batch-bar"/)
  assert.match(modal, /Send to agent/)
  assert.match(modal, /Clear/)
  assert.match(modal, /e\.key === 'Escape'[\s\S]{0,200}e\.preventDefault\(\)[\s\S]{0,60}e\.stopPropagation\(\)/)
  assert.equal(modal.includes('\u2014'), false, 'no em dashes in ChangesModal.jsx')
})

test('changes.css respects both reduced-motion signals and avoids em dashes', () => {
  const css = source('changes.css')
  assert.match(css, /@media \(prefers-reduced-motion: reduce\)/)
  assert.match(css, /html\[data-reduce-motion\]/)
  assert.match(css, /@media \(prefers-reduced-motion: no-preference\)/)
  assert.match(css, /html:not\(\[data-reduce-motion\]\)/)
  assert.equal(css.includes('\u2014'), false, 'no em dashes in changes.css')
})

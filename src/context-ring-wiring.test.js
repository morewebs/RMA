// The context ring draws only what an App reported. It once filled against a
// guessed 200k limit, which showed a chat at 4% as 60% full.

import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'

const read = (name) => readFileSync(new URL(name, import.meta.url), 'utf8')

test('no limit is guessed for an App that reported none', () => {
  const view = read('./ChatView.jsx')
  assert.match(view, /<ContextRing used=\{chat\.context\?\.used \?\? null\} window=\{chat\.context\?\.window \?\? null\} \/>/)
  assert.doesNotMatch(view, /200_000/)
  const ring = read('./ContextRing.jsx')
  assert.match(ring, /const frac = known && limit \?/)
  assert.match(ring, /known && !limit \? <span className="nc-ring-count">/)
})

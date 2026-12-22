import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'

// Compact settings zero the side padding of every `.pn-row`. The timer card is
// a bordered row, so without a stronger rule its text sits on the border.
test('the focus card keeps its side padding in compact settings', () => {
  const css = readFileSync(new URL('./features/focus/focus.css', import.meta.url), 'utf8')
  assert.match(css, /\.settings--compact \.stg-panel \.pn-row\.focus-card \{[^}]*padding-inline: var\(--space-3\);/)
})

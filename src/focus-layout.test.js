import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'

// Compact settings zero the side padding of every `.pn-row`. The timer card is
// a bordered row, so without a stronger rule its text sits on the border.
test('the focus card keeps its side padding in compact settings', () => {
  const css = readFileSync(new URL('./features/focus/focus.css', import.meta.url), 'utf8')
  assert.match(css, /\.focus-card \{[^}]*padding: var\(--space-3\) var\(--space-4\);/)
  // Compact settings once dropped the side padding of every row.
  const settings = readFileSync(new URL('./settings.css', import.meta.url), 'utf8')
  const compactRow = settings.match(/\.settings--compact \.stg-panel \.pn-row \{[^}]*\}/)?.[0]
  assert.ok(compactRow)
  assert.doesNotMatch(compactRow, /padding/)
})

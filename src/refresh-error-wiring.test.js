// The two silences the release walk found: a catalogue refresh whose request
// threw, and an endpoint list whose read failed. Both now say what happened in
// the pane's own error style and both offer the retry they need - and the
// retry reads the same call, not a second one.

import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'

const source = (file) => readFileSync(new URL(`./${file}`, import.meta.url), 'utf8')

test('a discover refresh that throws becomes a card with a Try again', () => {
  const pane = source('PluginDiscover.jsx')
  assert.match(pane, /import \{ errorCopy \} from '\.\/error-copy\.js'/)
  assert.match(pane, /setRefreshError\(\{ name, message: errorCopy\(err\) \}\)/)
  // The retry path clears the card before it asks again, so an old failure
  // does not sit beside a fresh attempt.
  assert.match(pane, /setRefreshError\(\(curr\) => \(curr\?\.name === name \? null : curr\)\)/)
  // Same card as the marketplace record errors, with the same button that
  // retries the same call.
  assert.match(pane, /\{refreshError && \(\s*<div className="pg-errors">/)
  assert.match(pane, /className="pg-error-card" role="alert"/)
  assert.match(pane, /Couldn&apos;t refresh \{marketplaceName\(refreshError\.name\)\}/)
  assert.match(pane, /\{refreshError\.message\}/)
  assert.match(pane, /onClick=\{\(\) => handleRetry\(refreshError\.name\)\}/)
  assert.match(pane, />\s*Try again\s*</)
})

test('a failed read of the model sources is the error state, not the empty state', () => {
  const pane = source('models/ModelsManager.jsx')
  // The failure comes before the empty line, and each has its own branch.
  const errorAt = pane.indexOf('These models could not be loaded.')
  const emptyAt = pane.indexOf('Use your ChatGPT plan')
  assert.ok(errorAt > 0 && emptyAt > errorAt)
  assert.match(pane, /: !connections \? \(/)
  assert.match(pane, /connectionsProblem\(loadError\)/)
  assert.match(pane, /onClick=\{reload\}[^>]*>Try again</)
  // A list that failed to refresh stays, and says that it may be old.
  assert.match(pane, /This list may be out of date\./)
})

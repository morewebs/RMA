// The console's own tree against the catalog rules (scripts/i18n.mjs).

import assert from 'node:assert/strict'
import test from 'node:test'

import { check, extract, scan } from '../../scripts/i18n.mjs'

test('the catalogs match what the code shows', () => {
  assert.deepEqual(check(), [])
  assert.ok(extract().keys.has('Language'))
})

// The files listed in not-text.json `checked` have every string wrapped. Add a
// file or folder there once it does.
test('checked files have no English outside t()', () => {
  assert.deepEqual(scan(), [])
})

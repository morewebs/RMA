import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'
import { PRIVACY_STATEMENT } from './privacy-statement.js'
import { searchSettings } from './settings-search.js'

const read = (path) => readFileSync(new URL(path, import.meta.url), 'utf8')

test('Settings and the README say the same thing', () => {
  assert.ok(read('../README.md').includes(PRIVACY_STATEMENT))
  const view = read('./SettingsView.jsx')
  assert.match(view, /data-stg="install-privacy"/)
  assert.match(view, /t\(PRIVACY_STATEMENT\)/)
  assert.ok(!PRIVACY_STATEMENT.includes('\u2014'))
})

test('the statement is found by the words a person would type', () => {
  for (const query of ['telemetry', 'privacy network', 'tracking']) {
    assert.ok(searchSettings(query).some((entry) => entry.key === 'install-privacy'), query)
  }
})

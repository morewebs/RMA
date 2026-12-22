import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'
import { findOverlay, overlayKind } from './overlay-entry.js'

test('an overlay window names its kind in the query', () => {
  assert.equal(overlayKind('?window=needs'), 'needs')
  assert.equal(overlayKind('?window=voice-bar'), 'voice-bar')
})

test('the console and a pop-out chat are not overlays', () => {
  for (const search of ['', '?window=', '?window=chat&chatId=a', '?window=../x', '?window=Needs', `?window=${'a'.repeat(49)}`]) {
    assert.equal(overlayKind(search), null, search)
  }
})

test('a feature supplies an overlay by the file name, never by a path from the query', () => {
  const load = () => {}
  const modules = { './features/attention/overlays/needs.jsx': load }
  assert.equal(findOverlay(modules, 'needs'), load)
  assert.equal(findOverlay(modules, 'eeds'), null)
  assert.equal(findOverlay(modules, null), null)
})

test('an overlay window starts no update timer and paints no page background', () => {
  const main = readFileSync(new URL('./main.jsx', import.meta.url), 'utf8')
  assert.match(main, /if \(!overlay && !isPopoutChatWindow\(\)\) startUpdateChecks\(\)/)
  const css = readFileSync(new URL('./overlay-entry.css', import.meta.url), 'utf8')
  assert.match(css, /html\[data-overlay\] #root \{[^}]*background: transparent;/)
})

// The context ring draws only what an App reported. It once filled against a
// guessed 200k limit, which showed a chat at 4% as 60% full.

import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'

const read = (name) => readFileSync(new URL(name, import.meta.url), 'utf8')

test('no limit is guessed for an App that reported none', () => {
  const view = read('./ChatView.jsx')
  assert.match(view, /used: chat\.context\?\.used \?\? null, window: chat\.context\?\.window \?\? null, added,/)
  assert.doesNotMatch(view, /200_000/)
  assert.match(view, /<div className="cv-under">(?:(?!<\/div>)[\s\S])*?<ContextRing/, 'it sits under the box, off the row')
  const ring = read('./context-card.jsx')
  assert.match(ring, /const frac = known && limit \?/)
  assert.match(ring, /known && !limit \? <span className="nc-ring-count">/)
})

test('the ring reads as a meter: a number beside it, colour only when room runs out', () => {
  assert.match(read('./context-card.jsx'), /\{known && <span className="nc-ring-count">\{pct\}%<\/span>\}/)
  const css = read('./contextring.css')
  assert.match(css, /--ring: var\(--text-2\);/)
  assert.doesNotMatch(css, /rgba\(255, 255, 255/, 'it shows in the light theme too')
})

test('the card opens from a button, not from a passing pointer', () => {
  assert.match(read('./ContextRing.jsx'), /<button type="button" className="nc-ring-button"[^\n]*aria-expanded=\{open\}/)
  const css = read('./contextring.css')
  assert.match(css, /\.nc-ring-wrap\[data-open\] \.nc-ctx-card/)
  assert.doesNotMatch(css, /:hover \.nc-ctx-card/)
})

test('a phone shows the number in its header and the card as a sheet', () => {
  assert.match(read('./ChatView.jsx'), /contextUse && !phone && \(/)
  assert.match(read('./ChatView.jsx'), /slashDialog === 'context' && phone && contextUse && <ContextSheet/)
  assert.match(read('./ChatHeader.jsx'), /<ContextMeter facts=\{contextFacts\} \/>/)
  assert.match(read('./ContextSheet.jsx'), /usePhoneSheet\(panelRef, onClose, true\)/)
})

test('Compact sends the App its own command and leaves the draft alone', () => {
  const view = read('./ChatView.jsx')
  assert.match(view, /canRunCommand\('compact', menus\.commands\)/)
  const action = view.match(/const summarizeChat = [\s\S]*?\n {2}\}\)/)?.[0] ?? ''
  assert.match(action, /sendPrompt\(chat\.id, '\/compact', \[\], \[\]\)/)
  assert.doesNotMatch(action, /clearSent|setText/)
})

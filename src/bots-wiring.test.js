// Wiring checks for the standalone OpenRemote Bots UI bundle:
// modal family contract, PickerMenu usage (no native <select>), App naming
// rule, dual reduced-motion gating, flat styling, StrictMode-safe persistence,
// and zero em dashes across all owned files.

import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'

const source = (file) => readFileSync(new URL(`./${file}`, import.meta.url), 'utf8')

const JSX_FILES = [
  'BotsView.jsx',
  'BotHome.jsx',
  'BotTemplateGallery.jsx',
  'BotEditorModal.jsx',
  'BotSchedule.jsx',
]

const ALL_FILES = [...JSX_FILES, 'bots.js', 'bots.css', 'bots.test.js', 'bots-wiring.test.js']

test('BotEditorModal follows the dv-modal family and shared dialog Esc layer', () => {
  const modal = source('BotEditorModal.jsx')
  assert.match(modal, /import '\.\/devices\.css'/)
  assert.match(modal, /className="dv-modal-backdrop"/)
  assert.match(modal, /className="dv-modal bt-modal"/)
  assert.match(modal, /className="dv-modal-head"/)
  assert.match(modal, /className="dv-modal-title"/)
  assert.match(modal, /className="dv-modal-close"/)
  assert.match(modal, /role="dialog"/)
  assert.match(modal, /aria-modal="true"/)
  assert.match(modal, /e\.target === e\.currentTarget/)
  assert.match(modal, /useBack\(open, onClose\)/)
  assert.match(modal, /useDialog\(panelRef, onClose, \{ open, esc: !picker \}\)/)
  assert.doesNotMatch(modal, /window\.addEventListener\(\s*'keydown'/)
  assert.match(modal, /import PickerMenu from '\.\/PickerMenu\.jsx'/)
  assert.match(modal, /import Toggle from '\.\/Toggle\.jsx'/)
  // All five configuration tabs are wired.
  for (const tabId of ['soul', 'memory', 'connectors', 'acl', 'import']) {
    assert.match(modal, new RegExp(`id: '${tabId}'`), `tab ${tabId} declared`)
  }
})

test('BotsView, BotHome, and BotTemplateGallery render required sections cleanly', () => {
  const view = source('BotsView.jsx')
  assert.match(view, /groupBotsForSidebar\(/)
  assert.match(view, /Needs you/)
  assert.match(view, /Pinned/)
  assert.match(view, /Bot Groups/)
  assert.match(view, /MAX_HANDOFF_HOPS/)
  // Persistence runs via workspaceRef outside React setState updater callbacks.
  assert.match(view, /workspaceRef\.current = next\s+setWorkspace\(next\)/)
  assert.doesNotMatch(view, /setWorkspace\(\([^)]*\)\s*=>[\s\S]{0,120}saveLocalBotsState/)

  const home = source('BotHome.jsx')
  assert.match(home, /from '\.\/row-confirm\.js'/)
  assert.match(home, /Needs you/)
  assert.match(home, /Open work/)
  assert.match(home, /Automations and suggestions/)
  assert.match(home, /GUARD_PRECEDENCE/)
  assert.match(home, /requiresExternalExposureWarning/)
  assert.match(home, /className="bt-reply-chip"/)

  const gallery = source('BotTemplateGallery.jsx')
  assert.match(gallery, /STARTER_TEMPLATES/)
  assert.match(gallery, /TEMPLATE_CATEGORIES/)
  assert.match(gallery, /filterTemplates\(/)
})

test('no Bots JSX component renders a native select or says harness in user-facing copy', () => {
  const allowedLiterals = new Set([
    './harness-manager.js',
    './harness-names.js',
    'harness_native',
    'harness_id',
  ])
  for (const file of JSX_FILES) {
    const text = source(file)
    assert.doesNotMatch(text, /<select\b/, `${file} must use PickerMenu instead of <select>`)
    const jsxStart = text.indexOf('return (')
    const jsx = jsxStart >= 0 ? text.slice(jsxStart) : text
    for (const match of jsx.matchAll(/(?<!=)>([^<>{]+)</g)) {
      assert.doesNotMatch(match[1], /\bharness(?:es)?\b/i, `${file} visible text must say App: ${match[1]}`)
    }
    for (const match of text.matchAll(/(['"`])((?:\\.|(?!\1)[^\\])*)\1/g)) {
      const value = match[2]
      if (allowedLiterals.has(value)) continue
      assert.doesNotMatch(value, /\bharness(?:es)?\b/i, `${file} literal must say App: ${value}`)
    }
  }
})

test('bots.css uses dark tokens, zero shadows, and respects reduced motion twice', () => {
  const css = source('bots.css')
  assert.match(css, /var\(--bg-app\)/)
  assert.match(css, /var\(--bg-side\)/)
  assert.match(css, /var\(--focus-ring\)/)
  assert.match(css, /var\(--green\)/)
  assert.match(css, /var\(--font-mono\)/)
  assert.doesNotMatch(css, /box-shadow/)
  assert.match(css, /@media \(prefers-reduced-motion: no-preference\)/)
  assert.match(css, /html:not\(\[data-reduce-motion\]\)/)
  assert.match(css, /@media \(prefers-reduced-motion: reduce\)/)
  assert.match(css, /html\[data-reduce-motion\]/)
})

test('zero em dashes (U+2014) appear in any Bots UI file', () => {
  for (const file of ALL_FILES) {
    assert.equal(source(file).includes('\u2014'), false, `${file} contains an em dash`)
  }
})

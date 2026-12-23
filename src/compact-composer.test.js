import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import { COMPACT_COMPOSER_VIEW_WIDTH, composerIsCompact, growsTall } from './compact-composer.js'

test('a view too narrow for the full row of pickers gets the compact composer', () => {
  // A 700 px window with the sidebar open leaves a 436 px view: the App
  // label crushed to "C..." and the model picker to a bare caret.
  assert.equal(composerIsCompact(436, false), true)
  assert.equal(composerIsCompact(COMPACT_COMPOSER_VIEW_WIDTH - 1, false), true)
})

test('a view wide enough keeps the full composer', () => {
  assert.equal(composerIsCompact(COMPACT_COMPOSER_VIEW_WIDTH, false), false)
  assert.equal(composerIsCompact(1016, false), false)
})

test('a narrow window is compact whatever the view measures', () => {
  assert.equal(composerIsCompact(1016, true), true)
})

test('a view not measured yet does not count as narrow', () => {
  assert.equal(composerIsCompact(0, false), false)
})

test('New chat measures its own width for the composer', () => {
  const source = readFileSync(new URL('./NewChat.jsx', import.meta.url), 'utf8')
  const ref = source.match(/useCompactComposer\((\w+)[,)]/)?.[1]
  assert.ok(ref, 'it passes its view to useCompactComposer')
  assert.match(source, new RegExp(`ref=\\{${ref}\\}`), `it attaches ${ref} to its view`)
})

test('the compact toolbar follows the class the view sets, in a split or not', () => {
  const css = readFileSync(new URL('./composer.css', import.meta.url), 'utf8')
  // A New chat narrowed by the sidebar is not in a split; its pickers must
  // still fold behind Chat options once the view marks the toolbar compact.
  assert.match(css, /:is\(\.cv-foot, \.nc-foot\)\.is-compact-composer > \.nc-pickers \{ display: none; \}/)
  assert.doesNotMatch(css, /\.split-area\.is-split \.nc-foot\)\.is-compact-composer/)
})

test('a chat keeps one button for what runs at every width', () => {
  const view = readFileSync(new URL('./ChatView.jsx', import.meta.url), 'utf8')
  assert.match(view, /`cv-foot is-compact-composer\$\{/)
  assert.doesNotMatch(view, /data-picker="(harness|model|effort|permission|endpoint)"/)
  for (const kind of ['harness', 'model', 'effort', 'permission', 'endpoint']) {
    assert.match(view, new RegExp(`picker\\?\\.kind === '${kind}'`), `${kind} still opens`)
  }
})

test('a message takes its own row once it wraps, and keeps it until it is cleared', () => {
  assert.equal(growsTall({ text: 'hi', tall: false, height: 21, line: 21 }), false)
  assert.equal(growsTall({ text: 'a long one', tall: false, height: 42, line: 21 }), true)
  // The wider row fits it on one line; going back would wrap it again.
  assert.equal(growsTall({ text: 'a long one', tall: true, height: 21, line: 21 }), true)
  assert.equal(growsTall({ text: '', tall: true, height: 21, line: 21 }), false)
})

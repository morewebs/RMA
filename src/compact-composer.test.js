import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import { COMPACT_CHAT_VIEW_WIDTH, composerIsCompact, growsTall } from './compact-composer.js'

test('a view too narrow for the full row of pickers gets the compact composer', () => {
  // A 700 px window with the sidebar open leaves a 436 px view: the App
  // label crushed to "C..." and the model picker to a bare caret.
  assert.equal(composerIsCompact(436, false), true)
  assert.equal(composerIsCompact(COMPACT_CHAT_VIEW_WIDTH - 1, false), true)
})

test('a view wide enough keeps the full composer', () => {
  assert.equal(composerIsCompact(COMPACT_CHAT_VIEW_WIDTH, false), false)
  assert.equal(composerIsCompact(1016, false), false)
})

test('a narrow window is compact whatever the view measures', () => {
  assert.equal(composerIsCompact(1016, true), true)
})

test('a view not measured yet does not count as narrow', () => {
  assert.equal(composerIsCompact(0, false), false)
})

test('New chat and the chat view measure their own width for the composer', () => {
  for (const file of ['./NewChat.jsx', './ChatView.jsx']) {
    const source = readFileSync(new URL(file, import.meta.url), 'utf8')
    assert.match(source, /useCompactComposer\((\w+)[,)]/, `${file} passes its view to useCompactComposer`)
    const ref = source.match(/useCompactComposer\((\w+)[,)]/)[1]
    assert.match(source, new RegExp(`ref=\\{${ref}\\}`), `${file} attaches ${ref} to its view`)
  }
})

test('the compact toolbar follows the class the view sets, in a split or not', () => {
  const css = readFileSync(new URL('./composer.css', import.meta.url), 'utf8')
  // A New chat narrowed by the sidebar is not in a split; its toolbar must
  // still tighten once the view marks it compact.
  assert.match(css, /\.cv-foot\.is-compact-composer > \.nc-pickers \{ flex-wrap: nowrap;/)
  assert.doesNotMatch(css, /\.nc-pickers \{ display: none; \}/, 'the App and the model are never hidden')
  assert.doesNotMatch(css, /\.split-area\.is-split \.cv-foot\.is-compact-composer/)
})

test('a chat folds its pickers at its own width', () => {
  assert.equal(composerIsCompact(COMPACT_CHAT_VIEW_WIDTH - 1, false, COMPACT_CHAT_VIEW_WIDTH), true)
  assert.equal(composerIsCompact(COMPACT_CHAT_VIEW_WIDTH, false, COMPACT_CHAT_VIEW_WIDTH), false)
})

test('a chat folds its pickers in a split, however wide its pane', () => {
  const view = readFileSync(new URL('./ChatView.jsx', import.meta.url), 'utf8')
  assert.match(view, /useCompactComposer\(viewRef, COMPACT_CHAT_VIEW_WIDTH, true\)/)
  assert.equal(composerIsCompact(1200, true, COMPACT_CHAT_VIEW_WIDTH), true)
  assert.match(view, /compactControls \? ' is-compact-composer' : ' is-full'/, 'on its own it has the full composer')
})

test('New chat has the chat\'s own message box, so the first message leaves it in place', () => {
  const read = (file) => readFileSync(new URL(file, import.meta.url), 'utf8')
  const page = read('./NewChat.jsx')
  assert.match(page, /useCompactComposer\(viewRef, COMPACT_CHAT_VIEW_WIDTH, compact\)/, 'it folds where a chat folds')
  assert.match(page, /useComposerGrow\(inputRef, text, compactControls\)/, 'and grows as a chat does')
  assert.match(page, /className="cv-composer"/)
  assert.match(page, /className="cv-box nc-box"/)
  assert.match(page, /className="cv-under"/)
  assert.match(page, /cv-foot nc-foot\$\{compactControls \? ' is-compact-composer' : ' is-full'\}\$\{phone \? ' is-stacked' : tall \? ' is-tall' : ''\}/)
  // The edges come from one place.
  assert.match(read('./chatview.css'), /:is\(\.chatview, \.newchat\) \{\s*--cv-gutter: 28px;\s*--cv-measure: 740px;/)
  for (const file of ['./newchat.css', './composer.css', './split.css']) {
    assert.doesNotMatch(read(file), /\.nc-box|\.nc-foot/, `${file} gives New chat no box of its own`)
  }
  // Nothing in the space over the box is in its flow, so neither moves the other.
  assert.match(read('./newchat.css'), /\.nc-welcome \{\s*position: absolute;\s*inset: 0 0 var\(--nc-rest\);/)
})

test('a message takes its own row once it wraps, and keeps it until it is cleared', () => {
  assert.equal(growsTall({ text: 'hi', tall: false, height: 21, line: 21 }), false)
  assert.equal(growsTall({ text: 'a long one', tall: false, height: 42, line: 21 }), true)
  // The wider row fits it on one line; going back would wrap it again.
  assert.equal(growsTall({ text: 'a long one', tall: true, height: 21, line: 21 }), true)
  assert.equal(growsTall({ text: '', tall: true, height: 21, line: 21 }), false)
})

test('a tight pane gives the message its own row from the start, so typing never moves the controls', () => {
  const css = readFileSync(new URL('./composer.css', import.meta.url), 'utf8')
  const tight = css.match(/@container workspace-pane \(max-width: 520px\) \{\s*\.cv-foot\.is-compact-composer[\s\S]*?\n\}/)?.[0]
  assert.ok(tight, 'composer.css keeps the tight-pane layout')
  assert.match(tight, /> textarea \{ order: -1; grid-column: 1 \/ -1;/)
  // The permission has a mark to stand for its name; the model has none.
  const hidden = [...css.matchAll(/([^{}]*)\{ display: none; \}/g)].flatMap(([, selectors]) => selectors.split(/,\n/))
    .filter((selector) => /\.nc-control-label\s*$/.test(selector))
  for (const selector of hidden) assert.match(selector, /\.nc-permission-icon ~ \.nc-control-label/, 'the model name shortens, it never disappears')
  // Folding changes the field's height but not its width, so it is measured again.
  const view = readFileSync(new URL('./ChatView.jsx', import.meta.url), 'utf8')
  assert.match(view, /useComposerGrow\(inputRef, text, compactControls\)/)
})

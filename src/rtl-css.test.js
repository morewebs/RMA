// Right to left: every sheet is written in start and end, and what has no
// logical form is in rtl.css.

import assert from 'node:assert/strict'
import { readFileSync, readdirSync } from 'node:fs'
import test from 'node:test'

import { rewrite, toLogical } from '../scripts/css-mechanical.mjs'

const root = new URL('./', import.meta.url)
const files = readdirSync(root, { recursive: true }).map((file) => file.replaceAll('\\', '/'))
// A Windows checkout ends lines with CRLF; the patterns below are written for LF.
const read = (file) => readFileSync(new URL(file, root), 'utf8').replaceAll('\r\n', '\n')
const sheets = files.filter((file) => file.endsWith('.css'))

test('the rewrite turns left and right into start and end', () => {
  const before = 'a {\n  margin-left: 4px;\n  right: 0 !important;\n  padding: 1px 2px 3px 4px;\n  border-radius: 0 8px 8px 0;\n  text-align: left;\n  transition: margin-left 1s;\n}\n'
  const after = toLogical(before)
  assert.equal(after, 'a {\n  margin-inline-start: 4px;\n  inset-inline-end: 0 !important;\n  padding-block: 1px 3px;\n  padding-inline: 4px 2px;\n  border-start-start-radius: 0;\n  border-start-end-radius: 8px;\n  border-end-end-radius: 8px;\n  border-end-start-radius: 0;\n  text-align: start;\n  transition: margin-inline-start 1s;\n}\n')
  assert.equal(toLogical(after), after)
  for (const kept of [
    'a { left: 50%; transform: translateX(-50%); }',
    'a { left: 4px; /* physical: a slider */ }',
    'a { padding-left: env(safe-area-inset-left); }',
    'a { margin: 1px 2px; border-radius: 4px 4px 0 0; }',
    '/* margin-left: 1px */ a:hover { color: red; }',
  ]) assert.equal(toLogical(kept), kept)
})

test('no sheet names a physical side without saying why (node scripts/css-mechanical.mjs rewrites it)', () => {
  assert.deepEqual(sheets.filter((file) => rewrite(read(file), file) !== read(file)), [])
})

test('monospaced text runs left to right', () => {
  const list = read('rtl.css').match(/html\[dir='rtl'\] :is\(\n([\s\S]*?)\n\) \{\n {2}direction: ltr;/)[1]
    .split(',\n').map((selector) => selector.trim())
  const uncovered = []
  for (const file of sheets) {
    for (const [, selectors, body] of read(file).replace(/\/\*[\s\S]*?\*\//g, '').matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
      if (!body.includes('var(--font-mono')) continue
      for (const selector of selectors.split(',').map((s) => s.trim().replace(/\s+/g, ' '))) {
        if (selector === ':root' || /(^|[ >])(pre|code|kbd|samp)$/.test(selector)) continue
        if (!list.includes(selector)) uncovered.push(`${file}: ${selector}`)
      }
    }
  }
  assert.deepEqual(uncovered, [], 'add these to the left-to-right list in rtl.css')
})

test('the page carries what logical properties cannot say', () => {
  assert.match(read('base.css'), /@import '\.\/rtl\.css';/)
  assert.match(read('base.css'), /--dir-sign: 1;/)
  const rtl = read('rtl.css')
  assert.match(rtl, /--dir-sign: -1;/)
  assert.match(rtl, /unicode-bidi: plaintext;/)
  assert.match(rtl, /\.rtl-flip \{\n {2}scale: -1 1;/)
  assert.match(rtl, /\.titlebar,/)
  assert.match(rtl, /\.titlebar \.rtl-flip \{\n {2}scale: none;/)
  // Overlay windows set only data-dir and keep their geometry.
  assert.doesNotMatch(rtl, /data-dir/)
})

const DIRECTIONAL = /<(CaretLeft|CaretRight|CaretDoubleLeft|CaretDoubleRight|CaretCircleLeft|CaretCircleRight|ArrowLeft|ArrowRight|ArrowBendUpLeft|PaperPlaneTilt|PaperPlaneRight)\b((?:\{[^{}]*\}|[^<>{}])*?)\/?>/g

test('icons that mean a direction are mirrored, and no mark is', () => {
  const bare = []
  for (const file of files.filter((f) => f.endsWith('.jsx'))) {
    // Split panes keep their sides in every language, so their arrows do too.
    const text = read(file).split('\n').filter((line) => !/label: 'Split (left|right)'/.test(line)).join('\n')
    for (const [, icon, attributes] of text.matchAll(DIRECTIONAL)) {
      if (!attributes.includes('rtl-flip')) bare.push(`${file}: ${icon}`)
    }
  }
  assert.deepEqual(bare, [], 'give these className="rtl-flip"')
  for (const mark of ['brand-marks.jsx', 'BotFace.jsx']) assert.doesNotMatch(read(mark), /rtl-flip/)
})

test('fields for addresses and commands run left to right, the composer follows its text', () => {
  assert.equal(read('EndpointManager.jsx').match(/dir="ltr"/g).length, 3)
  assert.match(read('PluginMarketplaces.jsx'), /id="pg-market-source" dir="ltr"/)
  assert.match(read('AddMcpServerModal.jsx'), /dir=\{\['command', 'args', 'url'\]\.includes\(key\) \? 'ltr'/)
  for (const file of ['AppProvidersEditor.jsx', 'AppSettingsPanel.jsx', 'BotEditorModal.jsx', 'Onboarding.jsx', 'SignInModal.jsx']) {
    assert.match(read(file), /dir="ltr"/, file)
  }
  assert.match(read('rtl.css'), /\.bw-address input,/)
  for (const file of ['ChatView.jsx', 'NewChat.jsx']) assert.match(read(file), /dir="auto"/, file)
})

test('inline styles measure from the start edge', () => {
  const physical = []
  for (const file of files.filter((f) => f.endsWith('.jsx'))) {
    for (const [line] of read(file).matchAll(/.*style=\{[^\n]*\b(marginLeft|marginRight|paddingLeft|paddingRight|left:|right:|textAlign: '(left|right)')[^\n]*/g)) {
      if (!line.includes('physical:')) physical.push(`${file}: ${line.trim()}`)
    }
  }
  assert.deepEqual(physical, [])
})

test('arrows that split a pane point where the pane will open', () => {
  for (const file of ['App.jsx', 'Sidebar.jsx', 'web/WebShell.jsx']) {
    const rows = read(file).split('\n').filter((line) => /label: 'Split (left|right)'/.test(line))
    assert.ok(rows.length, file)
    for (const line of rows) assert.doesNotMatch(line, /rtl-flip/, `${file}: ${line.trim()}`)
  }
})

test('what moves sideways by a distance moves the other way', () => {
  assert.match(read('web/web-shell.css'), /translate3d\(calc\(var\(--web-drawer-width\) \* var\(--dir-sign, 1\)\)/)
  assert.match(read('sidebar.css'), /\* var\(--selected-column\) \* var\(--dir-sign, 1\)/)
  assert.match(read('bot-setup.css'), /translate: calc\(13px \* var\(--dir-sign, 1\)\)/)
  assert.match(read('rtl.css'), /\.project-caret\.closed,\s+\.chat-fold-caret\.closed\s*\) \{\s+transform: rotate\(90deg\);/)
})

test('tab rows take arrows in reading order', () => {
  for (const file of ['AutomationsView.jsx', 'PluginsView.jsx']) assert.match(read(file), /\[mirrorArrow\(event\.key\)\]/, file)
})

test('a left to right field is not overruled by the rule for written text', () => {
  // :is() takes its most specific argument, so a descendant selector beside
  // `input` would outrank the address fields below it.
  const [, list] = read('rtl.css').match(/html\[dir='rtl'\] :is\(([^{}]*?input,\s+textarea\s*)\) \{/)
  assert.doesNotMatch(list, /\.cv-agent/)
  assert.match(read('rtl.css'), /\.cv-agent :is\(p, li/)
})

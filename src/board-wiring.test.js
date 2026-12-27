// Wiring checks for the Kanban Board view: registered route in STATIC_VIEWS,
// sidebar navigation item, shared PickerMenu dropdowns, App naming rule,
// dual reduced-motion gating, and zero em dashes.

import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'
import { stringLiterals } from './console-sources.js'

const source = (file) => readFileSync(new URL(`./${file}`, import.meta.url), 'utf8')

test('board is registered in STATIC_VIEWS and mounted by App.jsx', () => {
  const app = source('App.jsx')
  const line = app.match(/const STATIC_VIEWS = \[([^\]]+)\]/)
  assert.ok(line, 'App.jsx declares STATIC_VIEWS')
  assert.match(line[1], /'board'/, 'board is registered in STATIC_VIEWS')
  // Board stays a built-in; feature views join the same list from the registry.
  assert.match(line[1], /\.\.\.BOT_SURFACE_VIEWS, \.\.\.FEATURES\.ids$/, 'feature views are routes too')
  assert.match(app, /import BoardView from '\.\/BoardView\.jsx'/)
  assert.match(app, /import \{ boardStartSeed \} from '\.\/board\.js'/)
  assert.match(app, /view === 'board' \? \(\s*<BoardView/)
  assert.match(app, /onOpenChat=\{openSession\}/)
  assert.match(app, /onStartTask=\{startBoardTask\}/)
  for (const shell of [app, source('web/WebShell.jsx')]) {
    assert.match(shell, /boardDrafts\.start\(destination, card\.id, seed\.prompt\)/)
    assert.match(shell, /if \(isChatView\(id\)\) boardDrafts\.opened\(scopedComposerKey\('new', scope\), id\)/)
  }
})

test('Board is available through workspace navigation', () => {
  const sidebar = source('Sidebar.jsx')
  const tools = source('SidebarTools.jsx')
  assert.match(sidebar, /<SidebarTools[^>]+onSelect=\{onSelect\}/)
  assert.match(tools, /onClick=\{[^}]*\(\) => onSelect\(id\)\}/)
  assert.match(source('sidebar-tools.js'), /id: 'board', label: 'Board'/)
})

test('BoardView uses PickerMenu, row-confirm, App vocabulary, and no native select', () => {
  const view = source('BoardView.jsx')
  assert.match(view, /import PickerMenu from '\.\/PickerMenu\.jsx'/)
  assert.match(view, /from '\.\/row-confirm\.js'/)
  assert.doesNotMatch(view, /<select\b/, 'never renders a native select')
  // User-facing strings inside rendered JSX and string literals must say App, never harness.
  const quoted = stringLiterals(view)
  const jsx = view.slice(view.indexOf('<div className="board">'))
  const visibleText = [...jsx.matchAll(/(?<!=)>([^<>{]+)</g)].map((m) => m[1])
  for (const snippet of visibleText) {
    assert.doesNotMatch(snippet, /\bharness(?:es)?\b/i, `visible UI text must say App, found: ${snippet}`)
  }
  for (const str of quoted) {
    if (str.includes('harness-manager') || str.includes('harness-names')) continue
    assert.doesNotMatch(str, /\bharness(?:es)?\b/i, `string literal must say App, found: ${str}`)
  }
  assert.match(view, />App<\/span>/)
  assert.match(view, /Default App/)
  assert.match(view, /Start chat/)
  assert.equal(view.includes('\u2014'), false, 'no em dashes in BoardView.jsx')
})

test('board.css uses dark tokens, avoids shadows/em dashes, and respects reduced motion twice', () => {
  const css = source('board.css')
  assert.match(css, /var\(--bg-app\)/)
  assert.match(css, /var\(--surface-field\)/, 'fields stand off the page')
  assert.match(css, /var\(--accent\)/)
  assert.match(css, /var\(--green\)/)
  assert.match(css, /var\(--font-mono\)/)
  assert.doesNotMatch(css, /box-shadow/, 'flat surface styling without shadows')
  assert.match(css, /@media \(prefers-reduced-motion: no-preference\)/)
  assert.match(css, /html:not\(\[data-reduce-motion\]\)/)
  assert.match(css, /@media \(prefers-reduced-motion: reduce\)/)
  assert.match(css, /html\[data-reduce-motion\]/)
  assert.equal(css.includes('\u2014'), false, 'no em dashes in board.css')
})

// One block of CSS, from its selector line to the brace that closes it.
const rule = (css, selector) => {
  const start = css.indexOf(selector + ' {')
  return start < 0 ? '' : css.slice(start, css.indexOf('}', start) + 1)
}

test('every column title is as tall as the Pending column\'s + button, so the four labels share a line', () => {
  const css = source('board.css')
  const button = rule(css, '.bd-icon-btn').match(/height: (\d+)px/)?.[1]
  assert.match(rule(css, '.bd-col-title'), new RegExp(`min-height: ${button}px`))
  const coarse = css.slice(css.indexOf('@media (pointer: coarse)'))
  assert.match(rule(coarse, '  .bd-icon-btn'), /min-height: 40px/)
  assert.match(coarse, /\.bd-col-title \{\s*min-height: 40px;/)
})

test('in one column, an empty column shrinks to its header and one line', () => {
  const css = source('board.css')
  const single = css.slice(css.indexOf('@container board (max-width: 560px)'))
  assert.match(single, /\.bd-col:has\(\.bd-empty\) \{\s*min-height: 0;/)
})

test('columns and cards sit on the page, and only hover or a drag fills them', () => {
  const css = source('board.css')
  for (const selector of ['.bd-col', '.bd-col-head', '.bd-card', '.bd-editor', '.bd-empty-results']) {
    assert.doesNotMatch(rule(css, `\n${selector}`), /border:|border-[a-z-]*(?:color|width)|background|box-shadow/, selector)
  }
  assert.match(css, /\.bd-card:is\(:hover, :focus-within\) \{ background:/)
  assert.match(rule(css, '.bd-col.is-drop'), /background: var\(--surface-selected\)/)
})

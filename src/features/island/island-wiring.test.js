// How the island is attached to the shell and the console. Source text, because
// the console suite has no renderer.

import assert from 'node:assert/strict'
import { readFileSync, readdirSync } from 'node:fs'
import { test } from 'node:test'
import { findOverlay, overlayKind } from '../../overlay-entry.js'
import { TILE } from './corner.js'
import { STRIP, FOLDED, PANEL, HIT_MARGIN } from './geometry.js'

const read = (path) => readFileSync(new URL(`../../../${path}`, import.meta.url), 'utf8').replaceAll('\r\n', '\n')

test('?window=island shows the island, without the console startup screen', () => {
  const load = () => {}
  assert.equal(findOverlay({ './features/island/overlays/island.jsx': load }, overlayKind('?window=island')), load)
  assert.match(read('src/main.jsx'), /if \(overlay\) \{[^}]*getElementById\('ui-recovery'\)\?\.remove\(\)/s)
})

test('the page and the shell agree on the events, the commands and the sizes', () => {
  const shell = read('src-tauri/src/features/island.rs')
  const page = read('src/features/island/overlays/island.jsx')
  for (const event of ['island:cursor', 'island:folded-hover', 'island:screen-changed', 'island:prefs']) {
    assert.ok(shell.includes(`"${event}"`), `the shell sends ${event}`)
    assert.ok(page.includes(`'${event}'`), `the page hears ${event}`)
  }
  const ipc = read('src/features/island/island-ipc.js')
  const commands = ['island', 'island-settings'].flatMap((id) => JSON.parse(read(`src-tauri/features/${id}.json`)).commands)
  for (const command of commands) assert.ok(ipc.includes(`'${command}'`), command)
  const rules = read('src-tauri/src/features/island/rules.rs')
  const pair = ({ w, h }) => `(${w}.0, ${h}.0)`
  for (const [name, size] of [['PANEL', PANEL], ['FOLDED', FOLDED], ['STRIP', STRIP], ['TILE', { w: TILE, h: TILE }]]) {
    assert.ok(rules.includes(`const ${name}: (f64, f64) = ${pair(size)};`), name)
  }
  assert.ok(rules.includes(`const HIT_MARGIN: f64 = ${HIT_MARGIN}.0;`))
})

test('the island never mounts the console state', () => {
  for (const file of ['overlays/island.jsx', 'feed.js', 'model.js', 'views/Overview.jsx', 'views/Request.jsx']) {
    assert.doesNotMatch(read(`src/features/island/${file}`), /state\/console|ConsoleProvider|useConsole/, file)
  }
})

test('motion is gated by both switches, chat titles are private, and there are no em dashes', () => {
  const css = read('src/features/island/island.css')
  const gated = css.match(/@media \(prefers-reduced-motion: no-preference\) \{\n(?: {2}html:not\(\[data-reduce-motion\]\)[^{]*\{[^}]*\}\n\n?)+\}/)?.[0] ?? ''
  assert.match(gated, /transition:/)
  assert.doesNotMatch(css.replace(gated, ''), /transition/)
  assert.match(gated, /opacity var\(--motion-retract\)/, 'a hidden island fades away with its shape')
  // Content of a fixed size at the top: nothing in it moves as the shape resizes.
  assert.match(css, /\.isl-compact-button \{[^}]*inline-size: 286px;\s*block-size: 31px;/)
  assert.match(css, /\.isl-folded \{[^}]*inline-size: 100%;\s*block-size: 23px;/)
  for (const file of ['views/Overview.jsx', 'views/Request.jsx']) assert.match(read(`src/features/island/${file}`), / pv/, file)
  const files = readdirSync(new URL('.', import.meta.url), { recursive: true })
    .map((name) => name.replaceAll('\\', '/')).filter((name) => /\.(jsx?|css)$/.test(name) && !name.endsWith('.test.js'))
  for (const file of files) {
    assert.doesNotMatch(read(`src/features/island/${file}`), /\u2014/, file)
  }
})

test('device and Bot names blur in Privacy mode, tooltips included', () => {
  const overview = read('src/features/island/views/Overview.jsx')
  assert.match(overview, /<span className="pv">\{chat\.machine\}<\/span>/)
  assert.doesNotMatch(overview, /\[app, chat\.machine\]/)
  assert.match(overview, /isl-other-name\$\{[^}]*' pv'/)
  assert.match(overview, /title=\{hidden \? undefined : /, 'a tooltip would be a way to peek')
  assert.match(read('src/features/island/views/Request.jsx'), /startsWith\('bot:'\)[^\n]*pv|isl-sub\$\{[^}]*pv/)
})

test('a dropped file reaches a composer only through the shell, and is never sent', () => {
  const drop = read('src/features/island/use-drop.js')
  assert.match(drop, /postMessageWithAdditionalObjects/)
  const chat = read('src/features/island/chat-files.js')
  assert.match(chat, /invoke\('island_chat_files'/)
  assert.doesNotMatch(chat, /prompt\(|send\(/)
  assert.match(read('src/ChatView.jsx'), /useIslandFiles\(chat\.id, composerKey/)
  for (const capability of ['default', 'chat-window']) {
    assert.match(read(`src-tauri/capabilities/${capability}.json`), /allow-island-chat-files/, capability)
  }
})

test('nothing covers, folds away or types past a waiting card', () => {
  const page = read('src/features/island/overlays/island.jsx')
  assert.match(page, /setPage\(asked \? 'new' : viewOnOpen\(\{/)
  // A closed island keeps no typing view: reopening would take the keyboard.
  assert.match(page, /if \(!open\) setPage\('empty'\)/)
  // A start or a sent mail that lands late leaves what has taken its place.
  assert.equal(page.match(/shownRef\.current (?:!==|===) '(?:new|email)'/g)?.length, 2)
})

test('a field clicked again asks for the keyboard again', () => {
  for (const view of ['NewChat', 'Email']) {
    assert.match(read(`src/features/island/views/${view}.jsx`), /onPointerDown(=\{|: )[^\n]*onKeyboard\(/, view)
  }
  assert.match(read('src/features/island/overlays/island.jsx'), /onKeyboard=\{takeKeyboard\}/)
})

test('a drop the shell never answers does not hold the island open', () => {
  const drop = read('src/features/island/use-drop.js')
  assert.match(drop, /if \(!paths\?\.length\) return fail\(/)
  assert.match(drop, /later\(\(\) => fail\('no-answer'\), ANSWER_MS\)/)
})

test('a menu in the island stays on the shape, and off the button that opened it', () => {
  const view = read('src/features/island/views/NewChat.jsx')
  // Aligned to its button's left edge, neither list hangs off the island.
  assert.equal(view.match(/\{\.\.\.menus\.menu\} align="left"/g)?.length, 2)
  assert.match(read('src/features/island/overlays/island.jsx'), /blockSize: contentHeight\(drawn\.state, sizing\) - 1/)
  assert.match(read('src/features/island/island.css'),
    /\.is-corner\.at-bottom-left \.isl-open,\s*\.isl-shape\.is-corner\.at-bottom-right \.isl-open \{ top: auto; bottom: 0; \}/)
})

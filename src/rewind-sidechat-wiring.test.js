// Wiring and convention checks for TurnRevertModal and SideChatDrawer:
// dv-modal + useDialog + PickerMenu (no native <select>), errorCopy usage,
// row-confirm armed conflict override, StrictMode-safe side-chat storage,
// App naming rule, dual reduced-motion gating, zero shadows, zero em dashes.

import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'

const source = (file) => readFileSync(new URL(`./${file}`, import.meta.url), 'utf8')

const JSX_FILES = ['TurnRevertModal.jsx', 'SideChatDrawer.jsx']
const ALL_FILES = [
  'turn-revert.js',
  'turn-revert.test.js',
  'TurnRevertModal.jsx',
  'side-chat.js',
  'side-chat.test.js',
  'SideChatDrawer.jsx',
  'rewind-sidechat.css',
  'rewind-sidechat-wiring.test.js',
]

test('TurnRevertModal uses dv-modal family, useDialog, PickerMenu, errorCopy, and armed dirty override', () => {
  const modal = source('TurnRevertModal.jsx')
  assert.match(modal, /import '\.\/devices\.css'/)
  assert.match(modal, /import '\.\/rewind-sidechat\.css'/)
  assert.match(modal, /className="dv-modal-backdrop"/)
  assert.match(modal, /className="dv-modal rw-modal"/)
  assert.match(modal, /role="dialog"/)
  assert.match(modal, /aria-modal="true"/)
  assert.match(modal, /useBack\(open, onClose\)/)
  assert.match(modal, /useDialog\(panelRef, onClose, \{ open, esc: !pickerOpen \}\)/)
  assert.doesNotMatch(modal, /window\.addEventListener\(\s*'keydown'/)
  assert.match(modal, /import PickerMenu from '\.\/PickerMenu\.jsx'/)
  assert.match(modal, /import \{ errorCopy \} from '\.\/error-copy\.js'/)
  assert.match(modal, /from '\.\/row-confirm\.js'/)
  assert.match(modal, /conflict\.modified_paths/)
  assert.match(modal, /Override local edits and revert/)
  assert.match(modal, /Confirm overwrite and revert/)
})

test('SideChatDrawer wires /btw parsing, anchor card, takeaway callback, and StrictMode-safe storage', () => {
  const drawer = source('SideChatDrawer.jsx')
  assert.match(drawer, /import '\.\/rewind-sidechat\.css'/)
  assert.match(drawer, /from '\.\/side-chat\.js'/)
  assert.match(drawer, /parseBtwCommand\(/)
  assert.match(drawer, /buildSideChatBrief\(/)
  assert.match(drawer, /formatTakeawayForMain\(/)
  assert.match(drawer, /Send takeaway to main/)
  assert.match(drawer, /import \{ errorCopy \} from '\.\/error-copy\.js'/)
  assert.match(drawer, /from '\.\/row-confirm\.js'/)
  // Persistence runs outside React setState updater callbacks.
  assert.match(drawer, /sessionsRef\.current = next\s+setSessions\(next\)\s+saveSideChats\(next\)/)
  assert.doesNotMatch(drawer, /setSessions\(\([^)]*\)\s*=>[\s\S]{0,120}saveSideChats/)
})

test('neither JSX component renders native select or says harness in user-facing copy', () => {
  for (const file of JSX_FILES) {
    const text = source(file)
    assert.doesNotMatch(text, /<select\b/, `${file} must not render <select>`)
    const jsxStart = text.indexOf('return (')
    const jsx = jsxStart >= 0 ? text.slice(jsxStart) : text
    for (const match of jsx.matchAll(/(?<!=)>([^<>{]+)</g)) {
      assert.doesNotMatch(match[1], /\bharness(?:es)?\b/i, `${file} visible text must say App: ${match[1]}`)
    }
    for (const match of text.matchAll(/(['"`])((?:\\.|(?!\1)[^\\])*)\1/g)) {
      assert.doesNotMatch(match[2], /\bharness(?:es)?\b/i, `${file} literal must say App: ${match[2]}`)
    }
  }
})

test('rewind-sidechat.css uses dark tokens, avoids shadows, and respects reduced motion twice', () => {
  const css = source('rewind-sidechat.css')
  assert.match(css, /var\(--bg-app\)/)
  assert.match(css, /var\(--bg-side\)/)
  assert.match(css, /var\(--accent\)/)
  assert.match(css, /var\(--green\)/)
  assert.match(css, /var\(--font-mono\)/)
  assert.doesNotMatch(css, /box-shadow/)
  assert.match(css, /@media \(prefers-reduced-motion: no-preference\)/)
  assert.match(css, /html:not\(\[data-reduce-motion\]\)/)
  assert.match(css, /@media \(prefers-reduced-motion: reduce\)/)
  assert.match(css, /html\[data-reduce-motion\]/)
})

test('zero em dashes (U+2014) appear in any rewind/side-chat file', () => {
  for (const file of ALL_FILES) {
    assert.equal(source(file).includes('\u2014'), false, `${file} contains an em dash`)
  }
})

test('editing in a new chat says what it does, and takes the pictures and files along', () => {
  const chat = source('ChatView.jsx')
  assert.match(chat, /'Edit in a new chat'/)
  assert.doesNotMatch(chat, /Edit & rewind/)
  const edit = chat.slice(chat.indexOf('const editInNewChat'), chat.indexOf('const accountState'))
  assert.ok(edit.indexOf('picturesOf(item)') < edit.indexOf('forkBeforeMessage('), 'pictures are read before the chat is made')
  assert.match(edit, /attachments: \[\.\.\.documents, \.\.\.pictures\]/)
  for (const shell of ['App.jsx', 'web/WebShell.jsx', 'ChatWindowShell.jsx']) {
    assert.match(source(shell), /for \(const item of payload\.attachments \?\? \[\]\) addAttachment\(item, /, shell)
  }
})

test('a fork opens as itself, with its own permission, wherever it is made', () => {
  const app = source('App.jsx')
  assert.match(app, /focused\?\.view === null \? promotionMode\(mode, payload\.session, thisDevice\) : mode/)
  // The web list does not carry a fork yet when it opens.
  const web = source('web/WebShell.jsx')
  assert.match(web, /openInFocus\(payload\.chatId, payload\.session \?\? null\)/)
  assert.match(web, /sessions\.find\(\(row\) => row\.id === id\) \?\? opened/)

  const chat = source('ChatView.jsx')
  // The chip says the chat's word before the App's list or its account is read,
  // and only opens once both are.
  assert.match(chat, /attachmentHarness\s*\? permissionItems\.length > 0 && Boolean\(permissionValue \|\| !waitingForBoundAccount\)\s*: Boolean\(permissionValue\)/)
  assert.match(chat, /const canPickPermission = permissionItems\.length > 0 && !waitingForBoundAccount/)
  assert.match(chat, /lastCapabilities\?\.\(chat\.executor\)/)
  for (const file of ['state/console.jsx', 'web/console.jsx']) {
    assert.match(source(file), /takeSession\(chatId, reply\?\.result \?\? reply\)/, `${file} folds a saved setting into the chat`)
  }
})

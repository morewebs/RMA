// The dialog family's plumbing, pinned by source text because focus, inert and
// the Tab loop only exist in a browser. Every overlay that says
// role="dialog" gets it from dialog-focus.js - focus in on open, Tab kept
// inside, the rest of the app inert, focus back on the opener, and the Esc
// stack joined - so a modal cannot ship with a backdrop and no behaviour. A
// modal added later fails this test until it adopts the hook.

import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'
import { consoleSources } from './console-sources.js'

const dir = new URL('./', import.meta.url)
const source = (file) => readFileSync(new URL(file, dir), 'utf8')
// Feature folders included (src/features/<id>/), so a feature's dialog is held to it too.
const files = consoleSources((name) => name.endsWith('.jsx'))

// Not the dialog family, each for a reason:
// - the command palette is its own overlay with its own focus and its own Esc
//   (it backs one page before it closes), so the shared hook would regress it
// - keyboard.jsx, bot-panel-parts.jsx and MachinesView.jsx only name the
//   selector in a string
const EXCLUDED = {
  'CommandPalette.jsx': 'own focus and own Esc paging, not a dv-modal',
  'keyboard.jsx': 'names the selector, is not a dialog',
  'bot-panel-parts.jsx': 'names the selector, is not a dialog',
  'MachinesView.jsx': 'names the selector, is not a dialog',
}

test('every dialog in the console adopts the shared plumbing', () => {
  const dialogs = files.filter((name) => source(name).includes('role="dialog"'))
  // A sanity line: if the family shrank to nothing, the scan or the markup is
  // wrong, and a passing empty list would hide it.
  assert.ok(dialogs.length >= 10, `only ${dialogs.length} dialogs found; the scan is wrong`)
  const missing = dialogs.filter((name) => !(name in EXCLUDED) && !source(name).includes('useDialog('))
  assert.deepEqual(missing, [], `dialogs with no shared plumbing: ${missing.join(', ')}`)
})

test('an adopting dialog gives the hook a panel it can focus and trap', () => {
  const adopters = files.filter((name) => source(name).includes('useDialog('))
  const loose = adopters.filter((name) => !/ref=\{panelRef\}/.test(source(name)))
  assert.deepEqual(loose, [], `dialogs that pass no panel ref: ${loose.join(', ')}`)
  const unfocusable = adopters.filter((name) => !source(name).includes('tabIndex={-1}'))
  assert.deepEqual(unfocusable, [], `dialogs without a focusable panel: ${unfocusable.join(', ')}`)
})

test('the plumbing joins the Esc stack instead of answering the key itself', () => {
  const module = source('dialog-focus.js')
  assert.match(module, /import \{ useEscLayer \} from '\.\/esc-layer\.js'/, 'holds a layer from the stack')
  assert.match(module, /useEscLayer\(open && esc, onClose\)/, 'and passes its own open state')
  assert.ok(!module.includes("'Escape'"), 'the module never listens for the key itself')
  // The tab loop is the module's, and it is the tested rule that wraps the ends.
  assert.match(module, /tabTarget\(nodes\.length/, 'Tab goes through the tested rule')
})

test('the opener is read before the dialog takes the keyboard, and re-found if replaced', () => {
  const module = source('dialog-focus.js')
  // During render, not in the effect: by the time the effect runs the
  // dialog's own autoFocus has moved the keyboard inside it, and the effect
  // would remember the dialog's field as the place to return to.
  assert.match(module, /const opener = useRef\(null\)/, 'the opener is held across renders')
  assert.match(
    module,
    /captureOpener\(typeof document === 'undefined' \? null : document\.activeElement\)/,
    'read at render time',
  )
  assert.doesNotMatch(module, /const opener = document\.activeElement/, 'not from inside the effect')
  // And the restore can survive a list that redrew itself: the node first,
  // then the tag plus the name a person reads.
  assert.match(module, /focusOpener\(opener\.current\)/)
  assert.match(module, /aria-label/)
  assert.match(module, /isConnected/)
})
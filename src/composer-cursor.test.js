import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'
import { boxOf, cursorAfterPick, cursorStays, heldKeys, isAdrift } from './composer-cursor.js'

const read = (file) => readFileSync(new URL(file, import.meta.url), 'utf8')
const body = { isConnected: true, closest: () => null }
// A node is inside whatever `matches` names.
const node = (matches = [], more = {}) => ({
  isConnected: true, closest: (selector) => (matches.some((each) => selector.split(', ').includes(each)) ? {} : null), ...more,
})
const view = { contains: (other) => other.inView === true }
const stays = (more) => cursorStays({ body, view, active: body, by: 'pointer', ...more })

test('an opened chat takes a cursor that nothing holds', () => {
  assert.equal(stays({}), null)
  assert.equal(stays({ by: 'keys' }), null, 'after Enter in New chat')
  assert.equal(stays({ active: node([], { isConnected: false }) }), null, 'the button went with its screen')
  assert.equal(stays({ active: node(['[inert]']) }), null, 'or is folding away')
  assert.equal(stays({ active: node() }), null, 'a click on the chat’s row')
})

test('it does not take the cursor from what the person is doing', () => {
  assert.equal(stays({ layer: true }), 'layer')
  assert.equal(stays({ selecting: true }), 'selection')
  assert.equal(stays({ active: node(['textarea']) }), 'typing')
  assert.equal(stays({ active: node([], { inView: true }) }), 'here', 'a found message has its ring')
  assert.equal(stays({ active: node(), by: 'keys' }), 'list', 'the arrows keep their place')
})

test('a cursor is adrift only when what held it is gone', () => {
  assert.equal(isAdrift(null, body), true)
  assert.equal(isAdrift(body, body), true)
  assert.equal(isAdrift(node(), body), false)
})

test('keys typed while the next chat loads are kept for its message box, once', () => {
  let time = 0
  const keys = heldKeys(() => time)
  assert.equal(keys.press({ key: 'a' }), false, 'nothing is being switched')
  keys.begin()
  for (const key of ['س', 'l', 'x', 'Backspace', ' ']) assert.equal(keys.press({ key }), true, key)
  assert.equal(keys.press({ key: 'k', ctrlKey: true }), false, 'a shortcut is not text')
  assert.equal(keys.press({ key: '@', ctrlKey: true, altKey: true, altGraph: true }), true)
  assert.equal(keys.press({ key: 'Enter' }), false, 'and nothing is sent')
  keys.begin()
  assert.equal(keys.give(), 'سl @')
  assert.equal(keys.give(), '')
  keys.begin()
  keys.press({ key: 'a' })
  time = 10_000
  assert.equal(keys.give(), '', 'too late to be about that chat')
})

test('every message box of a chat follows the one rule', () => {
  for (const file of ['./ChatView.jsx', './BotStart.jsx']) assert.match(read(file), /useComposerCursor\(inputRef, viewRef, \{/, file)
  assert.doesNotMatch(read('./BotConversation.jsx'), /textarea'\)\?\.focus/)
  for (const shell of ['./App.jsx', './web/WebShell.jsx']) assert.match(read(shell), /cursorTo\(id\)/, shell)
  const hook = read('./useComposerCursor.js')
  assert.match(hook, /const off = !focused \|\| phone \|\| held/, 'no keyboard opens by itself on a phone')
  assert.match(hook, /useLayoutEffect\(\(\) => \{\s*if \(offNow\.current/, 'the cursor is there before the next key')
})

// A picker's button, in the view that `closest` finds first.
const opener = (view) => ({ closest: () => view })
const chat = (field) => ({ matches: () => true, querySelector: () => field })
const box = (more = {}) => ({ focused: 0, focus() { this.focused += 1 }, getClientRects: () => [{}], closest: () => null, ...more })

test('after a pick for a message, the cursor goes on in its box', () => {
  const field = box()
  assert.equal(boxOf(opener(chat(field))), field)
  assert.equal(cursorAfterPick(opener(chat(field))), true)
  assert.equal(field.focused, 1)
})

test('a picker in a dialog or a form gives the cursor back to its button', () => {
  const dialog = { matches: () => false, querySelector: () => assert.fail('no box behind a dialog') }
  for (const each of [opener(dialog), opener(null), null]) assert.equal(cursorAfterPick(each), false)
  const off = box({ disabled: true })
  assert.equal(cursorAfterPick(opener(chat(off))), false, 'and so does a box that is off')
  assert.equal(off.focused, 0)
})

test('only a pick moves the cursor on: not Escape, not a phone, not a menu of actions', () => {
  const menu = read('./PickerMenu.jsx')
  assert.match(menu, /pickedRef\.current && !phone && !actions && cursorAfterPick\(/)
  assert.equal(menu.match(/pickedRef\.current = true/g).length, 1)
  assert.match(menu, /onClick=\{\(\) => choose\(item\.id\)\}/)
  assert.match(menu, /!item\.disabled\) choose\(item\.id\)/)
  assert.match(menu, /if \(leaving && pickedRef\.current\) handOnRef\.current\(\)/, 'before the menu has faded')
})

import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'
import { cursorStays, heldKeys, isAdrift } from './composer-cursor.js'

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

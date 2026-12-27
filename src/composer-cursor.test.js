import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'
import { boxOf, cursorAfterPick, createSwitch, cursorStays, isAdrift, startsText } from './composer-cursor.js'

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

// The page's own field and drafts, as plain values.
const between = () => {
  const at = { time: 0, field: { value: '' }, drafts: {} }
  const write = (key, text) => { at.drafts[key] = (at.drafts[key] ?? '') + text }
  return Object.assign(at, { go: createSwitch({ field: at.field, write, now: () => at.time }) })
}

test('what is typed while the next chat loads goes to its message box, once', () => {
  const { go, field, drafts } = between()
  assert.equal(go.isOpen(), false, 'nothing is being switched')
  go.begin('chat')
  field.value = 'سl @'
  go.begin()
  assert.equal(go.to(), 'chat', 'a box that leaves does not forget which chat opens')
  assert.equal(go.take(), 'سl @')
  assert.equal(go.take(), '')
  assert.equal(go.isOpen(), false)
  assert.deepEqual(drafts, {})
})

test('a click, a slow chat or another chat never loses typed text: it is in the draft', () => {
  const at = between()
  at.go.begin('chat')
  at.field.value = 'one '
  at.go.settle()
  assert.deepEqual(at.drafts, { chat: 'one ' }, 'a click')
  at.time = 9000
  assert.equal(at.go.isOpen(), true, 'a chat may take longer than a moment')
  at.field.value = 'two '
  at.go.typed()
  at.time = 38_000
  assert.equal(at.go.isOpen(), true, 'and typing goes on')
  at.time = 90_000
  assert.equal(at.go.isOpen(), false)
  at.go.end()
  assert.equal(at.drafts.chat, 'one two ')
  at.go.begin('chat')
  at.field.value = 'three'
  at.go.begin('other')
  assert.deepEqual(at.drafts, { chat: 'one two three' }, 'words stay with their chat')
  assert.equal(at.go.take(), '')
})

test('keys pressed long after a switch that led to no chat are not kept for the next one', () => {
  const at = between()
  at.go.begin()
  at.field.value = 'a'
  at.time = 10_000
  at.go.begin('chat')
  assert.equal(at.go.take(), '')
})

test('text starts with a letter, a paste or an input method, not with a shortcut', () => {
  for (const key of ['a', 'س', ' ', '@', 'Process', 'Dead']) assert.equal(startsText({ key }), true, key)
  assert.equal(startsText({ key: 'v', ctrlKey: true }), true)
  assert.equal(startsText({ key: '@', ctrlKey: true, altKey: true, altGraph: true }), true)
  assert.equal(startsText({ key: 'k', ctrlKey: true }), false)
  for (const key of ['Enter', 'Escape', 'ArrowDown', 'Tab', 'Backspace']) assert.equal(startsText({ key }), false, key)
})

test('a phone keeps the keyboard for a person who is typing, and never opens it for one who is not', () => {
  const page = read('./composer-cursor.js')
  assert.match(page, /if \(document\.activeElement\?\.matches\('\.cv-box textarea'\)\) goBetween\(\)/)
  assert.match(page, /font-size:16px/)
  assert.match(read('./useComposerCursor.js'), /now\.current\.phone && !isHolding\(\)/)
  // Before the box goes, and before its words move.
  assert.match(read('./NewChat.jsx'), /holdTyping\(box, \{ lines: phone \}\)[\s\S]{0,200}moveComposer\(composerKey, box,[\s\S]{0,120}onOpen\(id\)/)
  assert.match(read('./BotStart.jsx'), /holdTyping\(created\.id, \{ lines: phone \}\)\s+moveComposer/)
  for (const shell of ['./App.jsx', './web/WebShell.jsx']) assert.match(read(shell), /viewOpened\(openingChat, /, shell)
})

test('every message box of a chat follows the one rule', () => {
  for (const file of ['./ChatView.jsx', './BotStart.jsx']) assert.match(read(file), /useComposerCursor\(inputRef, viewRef, \{/, file)
  assert.doesNotMatch(read('./BotConversation.jsx'), /textarea'\)\?\.focus/)
  for (const shell of ['./App.jsx', './web/WebShell.jsx']) assert.match(read(shell), /cursorTo\(id\)/, shell)
  const hook = read('./useComposerCursor.js')
  assert.match(hook, /const off = !focused \|\| held/)
  assert.match(hook, /useLayoutEffect\(\(\) => \{\s*if \(isOff\(\)/, 'the cursor is there before the next key')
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

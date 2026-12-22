import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'

import { copyCode, handleCodeCopy, COPIED_MS } from './md-copy.js'

function fakeButton(code) {
  const attributes = { 'aria-label': 'Copy code' }
  const button = {
    attributes,
    dataset: {},
    title: 'Copy code',
    setAttribute(name, value) { attributes[name] = value },
    closest: (selector) => (selector === '[data-md-copy]' ? button : null),
    parentElement: { querySelector: (selector) => (selector === 'pre code' ? { textContent: code } : null) },
  }
  return button
}

const clipboard = (writes) => ({ writeText: async (text) => { writes.push(text) } })

test('copies exactly the code, says so, and goes back after 1.5 s', async (context) => {
  context.mock.timers.enable({ apis: ['setTimeout'] })
  const writes = []
  const said = []
  const button = fakeButton('a < b\n  && c')
  assert.equal(await copyCode(button, { clipboard: clipboard(writes), announce: (words) => said.push(words) }), true)
  assert.deepEqual(writes, ['a < b\n  && c'])
  assert.equal(button.dataset.copied, 'true')
  assert.equal(button.attributes['aria-label'], 'Copied')
  assert.equal(button.title, 'Copied')
  assert.deepEqual(said, ['Copied'])
  context.mock.timers.tick(COPIED_MS - 1)
  assert.equal(button.dataset.copied, 'true')
  context.mock.timers.tick(1)
  assert.equal(button.dataset.copied, undefined)
  assert.equal(button.attributes['aria-label'], 'Copy code')
  assert.equal(COPIED_MS, 1500)
})

test('a second press restarts the wait instead of ending it early', async (context) => {
  context.mock.timers.enable({ apis: ['setTimeout'] })
  const button = fakeButton('x')
  const env = { clipboard: clipboard([]), announce: () => {} }
  await copyCode(button, env)
  context.mock.timers.tick(1000)
  await copyCode(button, env)
  context.mock.timers.tick(1000)
  assert.equal(button.dataset.copied, 'true')
  context.mock.timers.tick(500)
  assert.equal(button.dataset.copied, undefined)
})

test('falls back to the old copy command when the clipboard refuses', async (context) => {
  context.mock.timers.enable({ apis: ['setTimeout'] })
  const log = []
  const area = { style: {}, select: () => log.push('select'), remove: () => log.push('remove') }
  const doc = {
    createElement: () => area,
    body: { append: () => log.push('append') },
    execCommand: (command) => { log.push(command); return true },
  }
  const env = { clipboard: { writeText: async () => { throw new Error('denied') } }, doc, announce: () => {} }
  assert.equal(await copyCode(fakeButton('kept'), env), true)
  assert.equal(area.value, 'kept')
  assert.deepEqual(log, ['append', 'select', 'copy', 'remove'])
})

test('the older copy command hands the focus back', async (context) => {
  context.mock.timers.enable({ apis: ['setTimeout'] })
  const focused = []
  const doc = {
    activeElement: { focus: (options) => focused.push(options) },
    createElement: () => ({ style: {}, select() {}, remove() {} }),
    body: { append() {} },
    execCommand: () => true,
  }
  await copyCode(fakeButton('x'), { clipboard: undefined, doc, announce: () => {} })
  assert.deepEqual(focused, [{ preventScroll: true }])
})

test('a copy that did not happen is not reported as one', async () => {
  const doc = { createElement: () => ({ style: {}, select() {}, remove() {} }), body: { append() {} }, execCommand: () => false }
  const button = fakeButton('x')
  assert.equal(await copyCode(button, { clipboard: null, doc, announce: () => {} }), false)
  assert.equal(button.dataset.copied, undefined)
})

test('the delegated handler ignores presses outside a copy button', () => {
  assert.equal(handleCodeCopy({ target: { closest: () => null } }), null)
  assert.equal(handleCodeCopy({ target: null }), null)
})

test('every surface that draws an answer installs the handler', () => {
  for (const file of ['./ChatView.jsx', './NativeChatTranscript.jsx', './ArtifactPanel.jsx']) {
    const source = readFileSync(new URL(file, import.meta.url), 'utf8')
    assert.match(source, /onClick=\{handleCodeCopy\}/, file)
    assert.match(source, /'\.\/md-copy\.js'/, file)
  }
  const css = readFileSync(new URL('./md-copy.css', import.meta.url), 'utf8')
  assert.match(css, /@media \(prefers-reduced-motion: no-preference\) \{\s*html:not\(\[data-reduce-motion\]\)/)
  assert.doesNotMatch(css, /#[0-9a-f]{3,8}\b|rgba?\(|\u2014/i)
})

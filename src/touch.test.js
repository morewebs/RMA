// What a finger needs that a mouse does not: Android's own text selection on
// long-press, and menus that survive the soft keyboard closing.

import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'
import { dismissesOnResize, keepsNativeTextMenu } from './touch.js'

const WEB = { native: false, mobile: false }
const PHONE_APP = { native: true, mobile: true }
const DESKTOP_APP = { native: true, mobile: false }

test('a long-press keeps the system selection menu on the web and in the phone apps', () => {
  for (const pointerType of ['touch', 'pen']) {
    assert.equal(keepsNativeTextMenu({ pointerType }, WEB), true)
    assert.equal(keepsNativeTextMenu({ pointerType }, PHONE_APP), true)
  }
})

test('a mouse or the menu key still gets the console menu', () => {
  for (const pointerType of ['mouse', '']) {
    for (const where of [WEB, PHONE_APP, DESKTOP_APP]) {
      assert.equal(keepsNativeTextMenu({ pointerType }, where), false)
    }
  }
})

test('the desktop app has no engine menu, so touch gets the console one there', () => {
  assert.equal(keepsNativeTextMenu({ pointerType: 'touch' }, DESKTOP_APP), false)
})

test('a keyboard closing under a finger does not close a menu', () => {
  assert.equal(dismissesOnResize({ touch: true, openWidth: 412, width: 412 }), false)
  // Rotation and split screen change the width.
  assert.equal(dismissesOnResize({ touch: true, openWidth: 412, width: 915 }), true)
  // A desktop window resized by height only still strands the menu.
  assert.equal(dismissesOnResize({ touch: false, openWidth: 1200, width: 1200 }), true)
})

test('both shells and the menu use these rules', () => {
  const read = (path) => readFileSync(new URL(path, import.meta.url), 'utf8')
  for (const shell of ['./App.jsx', './web/WebShell.jsx']) {
    assert.match(read(shell), /if \(!el \|\| keepsNativeTextMenu\(e\)\) return\s+e\.preventDefault\(\)/)
  }
  assert.match(read('./ContextMenu.jsx'), /dismissesOnResize\(/)
})

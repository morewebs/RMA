// What a plugin's page hears about the screen it is on: only what truly
// covers its frame, and nothing on a desktop.
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import { frameLayout, sameLayout } from './plugin-layout.js'

const screen = { top: 0, left: 0, right: 390, bottom: 844 }
const safe = { top: 40, right: 0, bottom: 24, left: 0 }
const rect = (top, bottom, left = 0, right = 390) => ({ top, bottom, left, right, width: right - left, height: bottom - top })

test('a frame that ends above the bars has nothing to make room for', () => {
  const layout = frameLayout({ phone: true, frame: rect(92, 820), screen, safe, keyboard: 0 })
  assert.deepEqual(layout, { phone: true, safeArea: { top: 0, right: 0, bottom: 0, left: 0 }, keyboard: 0, textSize: 16 })
  assert.equal(frameLayout({ phone: true, frame: rect(92, 544), screen, safe, keyboard: 300 }).keyboard, 0)
})

test('a frame that runs to the edges hears what covers it', () => {
  const edge = frameLayout({ phone: true, frame: rect(92, 844), screen, safe, keyboard: 300 })
  assert.deepEqual(edge.safeArea, { top: 0, right: 0, bottom: 24, left: 0 })
  assert.equal(edge.keyboard, 300)
  // Half open, the drawer has moved the whole sheet and the frame with it.
  const moved = frameLayout({ phone: true, frame: rect(92, 844, 160, 550), screen: { ...screen, left: 160, right: 550 }, safe })
  assert.deepEqual(moved.safeArea, edge.safeArea)
})

test('a desktop page, or one with no size, is told of no bars', () => {
  assert.deepEqual(frameLayout({ phone: false, frame: rect(0, 844), screen, safe, keyboard: 300 }), { phone: false, safeArea: { top: 0, right: 0, bottom: 0, left: 0 }, keyboard: 0, textSize: 13 })
  assert.equal(frameLayout({ phone: true, frame: rect(0, 0, 0, 0), screen, safe, keyboard: 300 }).keyboard, 0)
})

test('the same layout is not told twice', () => {
  const at = (keyboard) => frameLayout({ phone: true, frame: rect(92, 844), screen, safe, keyboard })
  assert.ok(sameLayout(at(0), at(0)))
  assert.ok(!sameLayout(at(0), at(300)))
  assert.ok(!sameLayout(at(0), undefined))
})

test('the bridge gives a page the layout, haptics, sheets and the drawer its drags', () => {
  const read = (path) => readFileSync(new URL(path, import.meta.url), 'utf8').replace(/\r\n/g, '\n')
  const bridge = read('../public/plugin-bridge.js')
  for (const name of ['get layout()', 'onLayout(handler)', 'haptic:', 'sheet:']) assert.ok(bridge.includes(name), name)
  for (const name of ['--safe-', '--keyboard-height', '--text-size', 'data-phone']) assert.ok(bridge.includes(name), name)
  assert.match(bridge, /'touchmove',[\s\S]*?\{ passive: false \},/, 'a claimed drag stops the page scrolling under it')
  const host = read('plugins-host.jsx')
  assert.match(host, /if \(!live\.current\.phone \|\| !onScreen\(frame\)\) return\n/)
  assert.match(host, /if \(frame\.dragging\) passDrag\(iframe, \{ phase: 'cancel' \}\)/)
  assert.match(read('plugin-ui.css'), /\.plg-view-frame\[data-cover\]/)
})

import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'

import { submenuPlace } from '../context-menu.js'
import { fitPicker, fitTriggerPicker, resolvePickerSpot } from '../picker-anchor.js'
import { dirSign, inlineArrow, mirrorArrow } from './direction.js'

test('arrows follow the reading direction', () => {
  assert.equal(inlineArrow('ArrowRight', 'ltr'), 'next')
  assert.equal(inlineArrow('ArrowRight', 'rtl'), 'prev')
  assert.equal(inlineArrow('ArrowLeft', 'rtl'), 'next')
  assert.equal(inlineArrow('ArrowDown', 'rtl'), null)
  assert.equal(mirrorArrow('Home', 'rtl'), 'Home')
  assert.equal(dirSign('rtl'), -1)
  assert.equal(dirSign('ltr'), 1)
  assert.equal(dirSign(), 1)
})

const viewport = { width: 1000, height: 800 }
const size = { width: 200, height: 100 }
const trigger = { left: 500, right: 540, top: 100, bottom: 130, width: 40, height: 30 }

test('a menu lines up with the start or end edge of its button', () => {
  const at = (align, dir) => fitTriggerPicker(trigger, size, viewport, { align, dir }).left
  assert.equal(at('start', 'ltr'), 500)
  assert.equal(at('end', 'ltr'), 340)
  assert.equal(at('start', 'rtl'), 340)
  assert.equal(at('end', 'rtl'), 500)
  assert.equal(fitTriggerPicker(trigger, size, viewport).left, 500)
})

test('a pointer menu opens toward the end of the line and flips at the edge', () => {
  const at = (left, dir) => fitPicker({ left, top: 100 }, size, viewport, 'below', dir).left
  assert.equal(at(500, 'ltr'), 500)
  assert.equal(at(500, 'rtl'), 300)
  assert.equal(at(100, 'rtl'), 100)
  assert.equal(at(995, 'rtl'), 792)
  assert.equal(at(3, 'rtl'), 8)
  assert.equal(at(995, 'ltr'), 792)
})

test('a keyboard-opened menu starts at the start edge of its button', () => {
  assert.equal(resolvePickerSpot(null, trigger, 'ltr').left, 500)
  assert.equal(resolvePickerSpot(null, trigger, 'rtl').left, 540)
})

test('a submenu opens on the far side of its menu in a right to left page', () => {
  const menu = { left: 500, right: 700 }
  const place = (dir, box = menu) => submenuPlace({ menu: box, row: { left: box.left, top: 100, bottom: 130 }, list: { width: 160, height: 100 }, vw: 1000, vh: 800, dir }).left
  assert.equal(place('ltr'), 704)
  assert.equal(place('rtl'), 336)
  assert.equal(place('rtl', { left: 20, right: 220 }), 224)
})

const read = (file) => readFileSync(new URL(file, import.meta.url), 'utf8')

test('drags, keys and menus ask which way the page reads', () => {
  assert.match(read('../use-mobile-drawer.js'), /dirSign\(\)/)
  assert.match(read('../App.jsx'), /dirSign\(\)[\s\S]*inlineArrow\(e\.key\)|inlineArrow\(e\.key\)/)
  assert.match(read('../ArtifactPanel.jsx'), /nextDrawerWidthForKey\(mirrorArrow\(/)
  assert.match(read('../ContextMenu.jsx'), /inlineArrow\(e\.key\)/)
  assert.match(read('../TeamsView.jsx'), /inlineArrow\(event\.key\)/)
  assert.match(read('../BoardView.jsx'), /mirrorArrow\(/)
  assert.match(read('../PickerMenu.jsx'), /dir: direction\(\)/)
})

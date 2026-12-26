import assert from 'node:assert/strict'
import test from 'node:test'
import { TOAST_WIDTH, toastPlace } from './toast-place.js'

const rect = (left, top, width, height) => ({ left, top, width, height, right: left + width, bottom: top + height })

test('with a sidebar open the cards stand on the end of its list', () => {
  const place = toastPlace({ width: 1520, height: 949, list: rect(0, 180, 264, 680), boxes: [rect(500, 820, 760, 110)] })
  assert.deepEqual(place, { left: 8, width: 248, bottom: 97 })
})

test('a collapsed sidebar or a closed drawer is no place for a card', () => {
  for (const list of [null, rect(0, 180, 0, 680), rect(-264, 180, 264, 680)]) {
    assert.deepEqual(toastPlace({ width: 1520, height: 949, list }), { left: 1144, width: TOAST_WIDTH, bottom: 16 })
  }
})

test('a card stays above the message box it would cover', () => {
  assert.deepEqual(toastPlace({ width: 390, height: 844, list: null, boxes: [rect(8, 700, 374, 130)] }), { left: 16, width: 358, bottom: 152 })
})

test('a box elsewhere on the page does not lift the cards', () => {
  const boxes = [rect(380, 400, 760, 140), rect(0, 820, 600, 110)]
  assert.equal(toastPlace({ width: 1520, height: 949, list: null, boxes }).bottom, 16)
})

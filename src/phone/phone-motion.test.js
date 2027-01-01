// How the phone's surfaces move: springs a finger can catch, drags that are
// told apart from taps and scrolls, and the layers the drawer passes through.
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import { createDrag, dragAxis } from './drag.js'
import { passDrag, takePassedDrags } from './passed-drag.js'
import { scrolledInside } from './sheet.js'
import { SPRINGS, createSpeedometer, resist, restFor, samples, settleTime, spring } from './spring.js'

const read = (name) => readFileSync(new URL(name, import.meta.url), 'utf8').replace(/\r\n/g, '\n')
const css = read('./phone.css')
const rule = (selector) => {
  const at = css.indexOf(`\n${selector} {`)
  assert.notEqual(at, -1, `${selector} has a rule`)
  return css.slice(at, css.indexOf('}', at))
}
const layer = (selector) => Number(rule(selector).match(/z-index:\s*(\d+)/)?.[1])

test('every surface is nearly there after 200 ms and never overshoots visibly', () => {
  for (const [name, physics] of Object.entries(SPRINGS)) {
    const move = spring({ from: 0, to: 1, ...physics })
    assert.equal(move.at(0), 0)
    assert.ok(move.at(200) > 0.85, name)
    for (let t = 0; t < 900; t += 10) assert.ok(move.at(t) < 1.01, `${name} at ${t}`)
    assert.ok(settleTime(move, 0.0015) < 600, name)
  }
})

test('a move starts at the speed it was given and ends exactly at its end', () => {
  const move = spring({ from: 0.4, to: 1, velocity: 3, ...SPRINGS.drawer })
  assert.ok(Math.abs(move.speed(0) - 3) < 0.1)
  const frames = samples(move, 300)
  assert.equal(frames[0], 0.4)
  assert.equal(frames.at(-1), 1)
})

test('a release goes where the finger was going', () => {
  assert.equal(restFor([0, 1], 0.1, 0, 320), 0)
  assert.equal(restFor([0, 1], 0.6, 0, 320), 1)
  assert.equal(restFor([0, 1], 0.1, 500 / 320, 320), 1, 'a short flick opens')
  assert.equal(restFor([0, 1], 0.9, -500 / 320, 320), 0, 'a short flick back closes')
  assert.equal(restFor([0, 1], 0.45, 0.5, 320), 1, 'a slow push past the middle')
})

test('a pause before letting go is not a flick', () => {
  const meter = createSpeedometer()
  meter.add(0, 0)
  meter.add(16, 20)
  assert.ok(Math.abs(meter.read(16) - 1250) < 1)
  assert.equal(meter.read(300), 0)
})

test('past its end a surface answers less and less', () => {
  assert.equal(resist(0.5, 0, 1), 0.5)
  assert.equal(resist(2, 0, 1, 0.5), 1.5)
  assert.equal(resist(-1, 0, 1, 0), 0)
})

test('a drag is claimed after 8 px and only when it is clearly sideways', () => {
  assert.equal(dragAxis(6, 0), null)
  assert.equal(dragAxis(10, 2), 'x')
  assert.equal(dragAxis(10, 9), 'y')
})

test('a claimed drag starts from where it was claimed, and a cancel has no speed', () => {
  const seen = []
  const frame = { contains: () => true, setPointerCapture() {} }
  const target = { closest: () => null, parentElement: null, scrollWidth: 0, clientWidth: 0 }
  const drag = createDrag({ may: () => true, start: () => true, move: (d) => seen.push(d), end: (e) => seen.push(e) })
  const event = (x, at) => ({ pointerId: 1, isPrimary: true, pointerType: 'touch', button: 0, clientX: x, clientY: 0, timeStamp: at, target, currentTarget: frame })
  drag.onPointerDown(event(0, 0))
  drag.onPointerMove(event(5, 8))
  assert.deepEqual(seen, [])
  drag.onPointerMove(event(10, 16))
  drag.onPointerMove(event(30, 32))
  drag.onPointerCancel(event(30, 33))
  assert.deepEqual(seen, [0, 20, { velocity: 0, cancelled: true }])
})

test("a plugin page's drag joins the drawer's, and a finger on the app takes over from it", () => {
  const seen = []
  const plugin = { closest: () => null, parentElement: null, scrollWidth: 0, clientWidth: 0 }
  const button = { ...plugin }
  const frame = { contains: (el) => el === plugin || el === button, setPointerCapture: () => seen.push('captured') }
  const drag = createDrag({ may: () => true, start: () => true, move: (d) => seen.push(d), end: ({ cancelled }) => seen.push(cancelled ? 'cancelled' : 'ended') })
  const leave = takePassedDrags({ current: frame }, drag)
  passDrag(plugin, { phase: 'start', x: 0, y: 0, at: 0 })
  passDrag(plugin, { phase: 'move', x: 12, y: 0, at: 16 })
  passDrag(plugin, { phase: 'move', x: 40, y: 0, at: 32 })
  // No real finger is there to capture.
  assert.deepEqual(seen, [0, 28])
  drag.onPointerDown({ pointerId: 1, isPrimary: true, pointerType: 'touch', button: 0, clientX: 0, clientY: 0, timeStamp: 40, target: button, currentTarget: frame })
  assert.equal(seen.at(-1), 'cancelled')
  drag.onPointerUp({ pointerId: 1, timeStamp: 41 })

  // A page that goes away mid-drag lets go; one outside the frame has no say.
  passDrag(plugin, { phase: 'start', x: 0, y: 0, at: 50 })
  passDrag(plugin, { phase: 'move', x: 12, y: 0, at: 60 })
  passDrag(null, { phase: 'cancel' })
  assert.equal(seen.at(-1), 'cancelled')
  const before = seen.length
  passDrag({}, { phase: 'start', x: 0, y: 0, at: 70 })
  passDrag({}, { phase: 'move', x: 90, y: 0, at: 80 })
  leave()
  passDrag(plugin, { phase: 'start', x: 0, y: 0, at: 90 })
  passDrag(plugin, { phase: 'move', x: 90, y: 0, at: 99 })
  assert.equal(seen.length, before)
})

test('pulling down inside a scrolled list scrolls it instead of the sheet', () => {
  const panel = { scrollTop: 0, scrollHeight: 100, clientHeight: 100, parentElement: null }
  const list = { scrollTop: 0, scrollHeight: 400, clientHeight: 80, parentElement: panel }
  const row = { scrollTop: 0, scrollHeight: 20, clientHeight: 20, parentElement: list }
  assert.equal(scrolledInside(row, panel), false)
  list.scrollTop = 40
  assert.equal(scrolledInside(row, panel), true)
})

test('the sidebar waits under the page, and takes the taps once the drawer rests open', () => {
  const page = layer('.app-frame.is-mobile > .app-sheet')
  assert.match(css, /\.app-frame\.is-mobile > \.sidebar:has\(\.search:focus-within\) \{[^}]*z-index: 1;[^}]*visibility: hidden;/)
  assert.ok(page > 1)
  assert.match(css, /\.app-frame\.is-mobile\[data-drawer\] > \.sidebar \{ visibility: visible; \}/)
  const open = Number(css.match(/\[data-drawer='open'\] > \.sidebar \{ z-index: (\d+); \}/)?.[1])
  assert.ok(open > page)
  assert.match(css, /:is\(\.app-sheet, \.sidebar\) \* \{\s*touch-action: pan-y;/)
})

test('menus, pickers and dialogs are the one sheet on a phone', () => {
  for (const file of ['../PickerMenu.jsx', '../ContextMenu.jsx']) assert.match(read(file), /usePhoneSheet\(/, file)
  assert.match(read('../dialog-focus.js'), /panel\?\.matches\('\.dv-modal'\)\) return attachSheet\(/)
  assert.match(read('../dialog-focus.js'), /attachPage\(/)
  assert.match(read('../ViewPopup.jsx'), /attachPage\(/)
})

test('a second finger on a picture cancels the pending file swipe', () => {
  const target = { closest: (selector) => selector === '[data-pinch]' ? target : null, scrollWidth: 0, clientWidth: 0 }
  const event = { pointerId: 1, isPrimary: true, pointerType: 'touch', button: 0, clientX: 0, clientY: 0, timeStamp: 0, target, currentTarget: { contains: () => true } }
  const drag = createDrag({ may: () => true, start: () => true, move: () => assert.fail('unexpected swipe'), end: () => {} })
  drag.onPointerDown(event)
  drag.onPointerDown({ ...event, pointerId: 2, isPrimary: false })
  drag.onPointerMove({ ...event, clientX: 40, timeStamp: 32 })
  assert.equal(drag.active, false)
})

test('a drag that something inside has taken is left to it', () => {
  const seen = []
  const target = { closest: () => null, parentElement: null, scrollWidth: 0, clientWidth: 0 }
  const frame = { contains: () => true, setPointerCapture() {} }
  const drag = createDrag({ may: () => true, start: () => true, move: (d) => seen.push(d), end: () => {} })
  const event = (x, more) => ({ pointerId: 1, isPrimary: true, pointerType: 'touch', button: 0, clientX: x, clientY: 0, timeStamp: x, target, currentTarget: frame, ...more })
  drag.onPointerDown(event(0, { nativeEvent: { dragTaken: true } }))
  drag.onPointerMove(event(40))
  assert.deepEqual(seen, [])
})

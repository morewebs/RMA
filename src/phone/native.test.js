// The page's half of the phone shell: the keyboard moves the page once and
// what stands on it travels with it, and a back gesture leans on the surface
// it would close.
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import { createBackPreview } from './back-preview.js'
import { KEYBOARD_EVENT, createKeyboard, easingOf } from './native.js'

const read = (name) => readFileSync(new URL(name, import.meta.url), 'utf8').replace(/\r\n/g, '\n')

// A message box that stands on the keyboard, in a page 800 px high.
function page({ reduced = false } = {}) {
  let keyboard = 0
  const played = []
  const box = {
    style: { translate: '' },
    closest: () => null,
    getClientRects: () => [1],
    getBoundingClientRect: () => ({ top: 700 - keyboard, bottom: 800 }),
    animate(frames, options) {
      const animation = { frames, options, cancelled: false, cancel() { this.cancelled = true } }
      played.push(animation)
      return animation
    },
  }
  const doc = {
    activeElement: null,
    documentElement: {
      hasAttribute: () => reduced,
      style: { setProperty: (name, value) => { if (name === '--keyboard-height') keyboard = parseFloat(value) } },
    },
    querySelectorAll: (selector) => (selector === '.cv-composer' ? [box] : []),
  }
  const heard = []
  const win = { innerHeight: 800, dispatchEvent: (event) => heard.push([event.type, keyboard]) }
  return { doc, win, box, played, heard }
}

function withPage(options, run) {
  const saved = { document: globalThis.document, window: globalThis.window, Element: globalThis.Element }
  const made = page(options)
  globalThis.document = made.doc
  globalThis.window = {}
  globalThis.Element = class { animate() {} }
  try { run(made) } finally { Object.assign(globalThis, saved) }
}

test('the box travels from where it was with the time and curve of the keyboard', () => {
  withPage({}, ({ doc, win, played, heard }) => {
    createKeyboard(doc, win).to(300, 285, [0, 0.5, 1])
    assert.deepEqual(heard, [[KEYBOARD_EVENT, 300]], 'told once, with the new height in place')
    assert.equal(played.length, 1)
    assert.deepEqual(played[0].frames, [{ translate: '0 300px' }, { translate: '0 0' }])
    assert.deepEqual(played[0].options, { duration: 285, easing: 'linear(0, 0.5, 1)' })
  })
})

test('the box catches up with a keyboard that started before it heard', () => {
  withPage({}, ({ doc, win, played }) => {
    const keyboard = createKeyboard(doc, win)
    keyboard.to(300, 285, [0, 1], Date.now() - 20)
    assert.ok(played[0].currentTime >= 36 && played[0].currentTime < 285)
    keyboard.to(0, 285, [0, 1], Date.now() - 5000)
    assert.equal(played[1].currentTime, 285, 'never past its end')
  })
})

test('a keyboard that turns around drops the first move', () => {
  withPage({}, ({ doc, win, played }) => {
    const keyboard = createKeyboard(doc, win)
    keyboard.to(300, 285, [0, 1])
    keyboard.to(0, 285, [0, 1])
    assert.equal(played[0].cancelled, true)
    assert.equal(played[1].frames[0].translate, '0 -300px')
  })
})

test('with less motion, or no time, the page is just there', () => {
  withPage({ reduced: true }, ({ doc, win, played }) => {
    createKeyboard(doc, win).to(300, 285, [0, 1])
    assert.equal(played.length, 0)
  })
  withPage({}, ({ doc, win, played }) => {
    createKeyboard(doc, win).to(300)
    assert.equal(played.length, 0)
  })
})

test('a keyboard under a finger takes the box along and lets go of it at the end', () => {
  withPage({}, ({ doc, win, box }) => {
    const keyboard = createKeyboard(doc, win)
    keyboard.to(300)
    keyboard.move(180)
    assert.equal(box.style.translate, '0 120px')
    keyboard.to(0)
    assert.equal(box.style.translate, '')
  })
})

test('a curve without samples is a straight line', () => {
  assert.equal(easingOf([]), 'linear')
  assert.equal(easingOf([0, 1]), 'linear(0, 1)')
})

test('a back gesture leans on the newest surface only, and puts it back', () => {
  const log = []
  const surface = (name) => ({ lean: (by) => log.push([name, by]), rest: () => log.push([name, 'rest']) })
  let after
  const back = createBackPreview((run) => { after = run })
  back.add(surface('page'))
  const forget = back.add(surface('sheet'))
  back.start()
  back.move(0.5)
  back.move(2)
  back.cancel()
  assert.deepEqual(log.splice(0), [['sheet', 0.5], ['sheet', 1], ['sheet', 'rest']])

  back.start()
  back.done()
  forget()
  after()
  assert.deepEqual(log.splice(0), [], 'a surface that closed is left alone')

  back.start()
  back.move(0.3)
  back.done()
  after()
  assert.deepEqual(log, [['page', 0.3], ['page', 'rest']], 'one that stayed open goes back')
})

test('the phone shell is wired from the page to Kotlin', () => {
  const native = '../../src-tauri/'
  const kotlin = read(`${native}gen/android/app/src/main/java/space/moreweb/openremote/phone/PhoneShellPlugin.kt`)
  const page = read('./native.js')
  const caps = JSON.parse(read(`${native}capabilities/mobile.json`)).permissions
  for (const command of ['phone_haptic', 'phone_theme', 'phone_shared', 'phone_file', 'phone_lock', 'phone_set_lock',
    'phone_pressed', 'phone_notice', 'phone_clear_notice', 'phone_work', 'phone_ask_notices', 'phone_notice_settings']) {
    assert.match(read(`${native}build.rs`), new RegExp(`"${command}"`))
    assert.match(read(`${native}src/mobile.rs`), new RegExp(`crate::phone_shell::${command}`))
    assert.match(read(`${native}src/phone_shell.rs`), new RegExp(`pub async fn ${command}\\(`))
    assert.ok(caps.includes(`allow-${command.replaceAll('_', '-')}`))
  }
  // Every call Kotlin makes has an answer on the page.
  const calls = [...kotlin.matchAll(/tell\("(\w+)\(/g)].map((match) => match[1])
  assert.ok(calls.length >= 6)
  for (const call of new Set(calls)) assert.match(page, new RegExp(`\\b${call}:`), call)
  // The web view fills the screen: nothing pads it away from the bars.
  const activity = read(`${native}gen/android/app/src/main/java/space/moreweb/openremote/MainActivity.kt`)
  assert.doesNotMatch(activity, /setPadding|updatePadding/)
  assert.match(read(`${native}gen/android/app/proguard-rules.pro`), /-keep class space\.moreweb\.openremote\.phone\.PhoneShellPlugin/)
})
